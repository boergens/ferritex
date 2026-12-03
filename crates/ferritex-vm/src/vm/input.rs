//! Input stack, capacity limits and run budgets, and file/stream input (`\read`, `\write` text).

use super::*;

impl<'a> TexVm<'a> {
    /// Set the capacity limits and budgets of this run (TeX Live's defaults otherwise). Call it
    /// on the thread that will drive the VM: the native stack guard is measured from here.
    pub fn set_limits(&mut self, limits: ResourceLimits) {
        self.guard.limits = limits;
        self.guard.stack_base = crate::limits::stack_address();
        self.eqtb.save_size = limits.save_size;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.guard.deadline = limits.max_millis.map(|ms| {
                std::time::Instant::now() + std::time::Duration::from_millis(ms)
            });
        }
    }

    pub fn limits(&self) -> &ResourceLimits {
        &self.guard.limits
    }

    /// Why the run stopped early (capacity exceeded or budget used up), if it did.
    pub fn run_stop(&self) -> Option<&RunStop> {
        self.guard.stop.as_ref()
    }

    /// tex.web §94 `overflow`: "TeX capacity exceeded, sorry [<what>=<size>]". This is a fatal
    /// error: the VM reads no more input, so every caller unwinds and the engine finishes with
    /// what it has.
    pub(in crate::vm) fn overflow(&mut self, what: &'static str, size: usize) {
        if self.guard.stop.is_some() {
            return;
        }
        let span = self.current_error_span();
        self.report(
            Severity::Error,
            span,
            format!("TeX capacity exceeded, sorry [{what}={size}]"),
        );
        self.stop_run(RunStop::Capacity(what, size));
    }

    /// Report a capacity overflow detected by the layout engine and stop the run.
    pub fn capacity_exceeded(&mut self, what: &'static str, size: usize) {
        self.overflow(what, size);
    }

    /// Stop the run because a step or time budget ran out.
    pub(in crate::vm) fn interrupt(&mut self, why: &'static str) {
        if self.guard.stop.is_some() {
            return;
        }
        let span = self.current_error_span();
        self.report(Severity::Error, span, format!("interrupted: {why}"));
        self.stop_run(RunStop::Interrupted(why));
    }

    pub(in crate::vm) fn stop_run(&mut self, stop: RunStop) {
        self.guard.stop = Some(stop);
        // Free the input (it may be what exhausted memory); `next_raw_token` returns `None`
        // from now on.
        self.input_stack.clear();
        self.guard.input_tokens = 0;
    }

    /// Location for an error message: the innermost file being read.
    pub(in crate::vm) fn current_error_span(&self) -> SourceSpan {
        for frame in self.input_stack.iter().rev() {
            if let InputFrame::Source { file_id, pos, line, .. } = frame {
                return SourceSpan::new(*file_id, *pos as u32, *pos as u32, *line);
            }
        }
        SourceSpan::new(FileId::MAIN, self.outer_main_offset, self.outer_main_offset, self.outer_main_line)
    }

    /// Count one step of the run (a token list or file pushed onto the input stack) against
    /// the step and time budgets. Returns `false` when the run has been stopped.
    #[inline]
    pub(in crate::vm) fn count_step(&mut self) -> bool {
        let g = &mut self.guard;
        g.steps += 1;
        if let Some(max) = g.limits.max_steps {
            if g.steps > max {
                self.interrupt("step limit reached");
                return false;
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        if g.steps & 0x3fff == 0 {
            if let Some(deadline) = g.deadline {
                if std::time::Instant::now() >= deadline {
                    self.interrupt("time limit reached");
                    return false;
                }
            }
        }
        true
    }

    /// Pop the top input frame (TeX's `pop_input` / `end_token_list`), keeping the token count
    /// of the input stack up to date.
    #[inline]
    pub(in crate::vm) fn pop_frame(&mut self) -> Option<InputFrame> {
        let mut frame = self.input_stack.pop();
        if let Some(f) = &mut frame {
            self.guard.input_tokens = self.guard.input_tokens.saturating_sub(f.token_len());
            match f {
                InputFrame::Macro { args, .. } => {
                    for mut v in args.drain(..) {
                        if self.token_vec_pool.len() < 512 && v.capacity() > 0 && v.capacity() <= 4096 {
                            v.clear();
                            self.token_vec_pool.push(v);
                        }
                    }
                    let outer = std::mem::take(args);
                    if self.args_vec_pool.len() < 256 && outer.capacity() > 0 && outer.capacity() <= 16 {
                        self.args_vec_pool.push(outer);
                    }
                }
                InputFrame::Tokens { tokens, .. } => {
                    let mut v = std::mem::take(tokens);
                    if self.token_vec_pool.len() < 512 && v.capacity() > 0 && v.capacity() <= 4096 {
                        v.clear();
                        self.token_vec_pool.push(v);
                    }
                }
                _ => {}
            }
        }
        frame
    }

    /// Pop finished token lists off the top of the input stack ("conserve stack space",
    /// tex.web §325 `back_input`, §390 `macro_call`), so that tail calls such as
    /// `\def\a{\a}\a` run in constant space.
    #[inline]
    pub(in crate::vm) fn pop_finished_token_frames(&mut self) {
        while self.input_stack.last().is_some_and(InputFrame::is_finished) {
            self.pop_frame();
        }
    }

    /// Push a token list or file onto the input stack (`push_input`, tex.web §321), enforcing
    /// TeX's `stack_size`, `max_in_open` and (approximately) `main_memory`.
    pub(in crate::vm) fn push_frame(&mut self, frame: InputFrame) {
        if self.guard.stop.is_some() || !self.count_step() {
            return;
        }
        self.pop_finished_token_frames();
        if self.input_stack.len() >= self.guard.limits.stack_size {
            self.overflow("input stack size", self.guard.limits.stack_size);
            return;
        }
        match &frame {
            InputFrame::Tokens { .. } | InputFrame::Macro { .. } | InputFrame::Backed { .. } => {
                let n = frame.token_len();
                self.guard.input_tokens += n;
                if self.guard.input_tokens > self.guard.limits.main_memory {
                    // The running count may over-estimate; recount before failing.
                    let exact: usize =
                        self.input_stack.iter().map(InputFrame::token_len).sum::<usize>() + n;
                    self.guard.input_tokens = exact;
                    if exact > self.guard.limits.main_memory {
                        self.overflow("main memory size", self.guard.limits.main_memory);
                        return;
                    }
                }
            }
            InputFrame::Source { .. } => {
                // tex.web §328 `begin_file_reading`: "text input levels".
                let open = self
                    .input_stack
                    .iter()
                    .filter(|f| matches!(f, InputFrame::Source { .. }))
                    .count();
                if open >= self.guard.limits.max_in_open {
                    self.overflow("text input levels", self.guard.limits.max_in_open);
                    return;
                }
            }
        }
        self.input_stack.push(frame);
    }

    #[inline]
    pub(in crate::vm) fn next_raw_token(&mut self) -> Option<Token> {
        if self.guard.stop.is_some() {
            return None;
        }
        loop {
            if self.input_stack.len() == 1 {
                if let InputFrame::Source {
                    file_id: FileId::MAIN,
                    pos,
                    line,
                    ..
                } = &self.input_stack[0]
                {
                    self.outer_main_offset = *pos as u32;
                    self.outer_main_line = *line;
                }
            }
            let top = self.input_stack.last_mut()?;
            if let Some(tok) = top.next_raw_token(&self.eqtb, self.interner, self.par_cs) {
                if tok.kind == TokenKind::ControlSeq(self.noexpand_marker_cs) {
                    // tex.web §358: the token after a dont_expand marker is delivered as is,
                    // and if it is expandable it means \relax (no_expand_flag) this once.
                    if let Some(t) = top.next_raw_token(&self.eqtb, self.interner, self.par_cs) {
                        self.dont_expand = self.token_is_expandable(t);
                        return Some(t);
                    }
                    continue;
                }
                self.dont_expand = false;
                if self.scan_status.status != ScannerStatus::Normal && self.is_outer_macro(tok) {
                    // §357: an \outer macro where it is not allowed.
                    match self.check_outer_validity(Some(tok), tok.span) {
                        OuterRecovery::Deliver(t) => return Some(t),
                        OuterRecovery::Stop => return None,
                        OuterRecovery::Continue => continue,
                    }
                }
                return Some(tok);
            }
            // e-TeX §362: when a file or `\scantokens` pseudo-file ends, `\everyeof` is
            // inserted first (once), and the file is closed when it is reached again; not
            // after `\endinput` (force_eof).
            if let Some(InputFrame::Source {
                eof_seen,
                snippet: false,
                force_eof,
                ..
            }) = self.input_stack.last_mut()
            {
                if !*eof_seen && !*force_eof {
                    *eof_seen = true;
                    if let Some(eof_toks) = self.eqtb.toks(ToksReg::EVERY_EOF).cloned() {
                        if !eof_toks.is_empty() {
                            self.push_tokens((*eof_toks).clone());
                            continue;
                        }
                    }
                }
            }
            let popped = self.pop_frame();
            if let Some(InputFrame::Source {
                snippet: false,
                file_id,
                pos,
                line,
                ..
            }) = popped
            {
                if self.scan_status.status == ScannerStatus::Normal {
                    continue;
                }
                // §362: check_outer_validity at the end of a file.
                let at = SourceSpan::new(file_id, pos as u32, pos as u32, line);
                match self.check_outer_validity(None, at) {
                    OuterRecovery::Deliver(t) => return Some(t),
                    OuterRecovery::Stop => return None,
                    OuterRecovery::Continue => continue,
                }
            }
        }
    }

    /// Whether `tok` is a control sequence that is an `\outer` macro.
    pub(in crate::vm) fn is_outer_macro(&self, tok: Token) -> bool {
        match tok.kind {
            TokenKind::ControlSeq(id) => match self.eqtb.cs(id) {
                CsBinding::Macro(mid) => self.macros.get(mid).outer,
                _ => false,
            },
            _ => false,
        }
    }

    /// tex.web §336 check_outer_validity: a file ended (`outer` is `None`) or an `\outer`
    /// macro turned up while TeX was skipping conditional text, defining a macro, reading
    /// macro arguments or absorbing a token list. The `\outer` macro is backed up and replaced
    /// by a space (§337); recovery tokens are inserted (§339): a frozen `\fi` when skipping, a
    /// `}` for definitions and token lists; a runaway argument ends the macro call.
    pub(in crate::vm) fn check_outer_validity(&mut self, outer: Option<Token>, span: SourceSpan) -> OuterRecovery {
        let status = self.scan_status.status;
        if let Some(t) = outer {
            self.back_input(t);
        }
        let after = match outer {
            Some(_) => OuterRecovery::Deliver(Token::new(
                TokenKind::Char {
                    ch: ' ',
                    cat: CatCode::Space,
                },
                span,
            )),
            None => OuterRecovery::Continue,
        };
        let esc = self.escape_prefix_str();
        if status == ScannerStatus::Skipping {
            let (name, unless, line) = self.cond_stack.last().map_or(("if", false, 0), |f| {
                (Self::prim_id_name(f.cur_if), f.unless, f.line)
            });
            let unless = if unless { format!("{esc}unless") } else { String::new() };
            self.report(
                Severity::Error,
                span,
                format!("Incomplete {unless}{esc}{name}; all text was ignored after line {line}"),
            );
            let fi = self.interner.intern(FROZEN_FI);
            self.push_tokens(vec![Token::new(TokenKind::ControlSeq(fi), span)]);
            return after;
        }
        // §338 Tell the user what has run away and try to recover.
        let what = match status {
            ScannerStatus::Defining => "definition",
            ScannerStatus::Matching => "use",
            _ => "text",
        };
        let who = self
            .scan_status
            .warning_index
            .map_or_else(String::new, |id| self.sprint_cs(id));
        let head = if outer.is_some() {
            "Forbidden control sequence found"
        } else {
            "File ended"
        };
        self.report(Severity::Error, span, format!("{head} while scanning {what} of {who}"));
        if status == ScannerStatus::Matching {
            self.scan_status.aborted_call = true;
            return OuterRecovery::Stop;
        }
        let rbrace = Token::new(
            TokenKind::Char {
                ch: '}',
                cat: CatCode::EndGroup,
            },
            span,
        );
        self.back_input(rbrace);
        after
    }

    /// Runs `f` with `scanner_status` set to normal, as TeX does where `\outer` macros are
    /// allowed (`\ifx`, `\ifdefined`, `\noexpand`, `\string`, `\meaning`).
    pub(in crate::vm) fn with_normal_scanner<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let saved = self.scan_status.status;
        self.scan_status.status = ScannerStatus::Normal;
        let r = f(self);
        self.scan_status.status = saved;
        r
    }

    /// Insert a token list into the input (TeX's `back_list` / `begin_token_list`). Finished
    /// token lists are dropped first (tex.web §325/§390), so tail-recursive macros run in
    /// constant input-stack depth.
    pub(in crate::vm) fn push_tokens(&mut self, tokens: Vec<Token>) {
        if !tokens.is_empty() {
            self.push_frame(InputFrame::Tokens { tokens, cursor: 0 });
        }
    }

    /// Register a file opened for reading and return the id its tokens will carry.
    pub(in crate::vm) fn register_input_file(&mut self, name: &str) -> FileId {
        if let Some(pos) = self.input_files.iter().position(|f| f == name) {
            return FileId((pos + 1) as u16);
        }
        if self.input_files.len() + 1 >= FileId::BUILTIN.0 as usize {
            return FileId(FileId::BUILTIN.0 - 1);
        }
        self.input_files.push(name.to_string());
        FileId(self.input_files.len() as u16)
    }

    pub(in crate::vm) fn normalize_scratch_filename(path: &str) -> &str {
        let p = path.trim().trim_matches('"').trim();
        p.strip_prefix("./").unwrap_or(p)
    }

    pub(in crate::vm) fn lookup_virtual_or_vfs_bytes(&self, path: &str) -> Option<Arc<[u8]>> {
        let trimmed = path.trim();
        if trimmed.is_empty() || trimmed.starts_with("[]") || trimmed.starts_with(':') {
            return None;
        }
        let norm = Self::normalize_scratch_filename(trimmed);
        if let Some(lines) = self.scratch_files.get(norm) {
            let mut joined = lines.join("\n");
            if !joined.is_empty() {
                joined.push('\n');
            }
            return Some(Arc::from(joined.as_bytes()));
        }
        self.vfs.read_file(norm)
    }

    /// Look up a file strictly in the paper's own directory (or current source file's
    /// subdirectory, or `\begin{filecontents}` scratch files) — NEVER in system TeX Live trees.
    pub(in crate::vm) fn lookup_local_only_bytes(&self, filename: &str) -> Option<(String, Arc<[u8]>)> {
        let trimmed = filename.trim();
        if trimmed.is_empty() || trimmed.starts_with("[]") || trimmed.starts_with(':') || trimmed.starts_with('/') {
            return None;
        }
        let norm = Self::normalize_scratch_filename(trimmed);
        if norm.is_empty() || norm.contains("..") {
            return None;
        }
        let read_one = |cand: &str| -> Option<Arc<[u8]>> {
            if let Some(lines) = self.scratch_files.get(cand) {
                let mut joined = lines.join("\n");
                if !joined.is_empty() {
                    joined.push('\n');
                }
                return Some(Arc::from(joined.as_bytes()));
            }
            self.vfs.read_local_file(cand)
        };
        // Check current innermost open source file's directory first (if nested in a subdirectory).
        for frame in self.input_stack.iter().rev() {
            if let InputFrame::Source {
                file_id,
                snippet: false,
                ..
            } = frame
            {
                let cur_file = if *file_id == FileId::MAIN {
                    Some(self.main_file_name.as_str())
                } else {
                    let idx = (file_id.0 as usize).checked_sub(1);
                    idx.and_then(|i| self.input_files.get(i).map(String::as_str))
                };
                if let Some(cf) = cur_file {
                    if let Some((dir, _)) = cf.rsplit_once('/') {
                        let clean_dir = dir.trim_start_matches("./");
                        if !clean_dir.is_empty() && !clean_dir.starts_with('/') && !clean_dir.contains("..") {
                            let sub_cand = format!("{clean_dir}/{norm}");
                            if let Some(bytes) = read_one(&sub_cand) {
                                return Some((sub_cand, bytes));
                            }
                        }
                    }
                }
                break;
            }
        }
        read_one(norm).map(|bytes| (norm.to_string(), bytes))
    }

    pub(in crate::vm) fn read_input_filename(&mut self) -> String {
        // Supports both `\input{foo}` (LaTeX) and `\input hyphen ` (Plain TeX space-delimited!)
        while let Some(tok) = self.next_expanded_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::Char {
                    cat: CatCode::BeginGroup,
                    ..
                } => {
                    let raw = self.read_balanced_group_already_opened();
                    let exp = self.expand_token_vec(raw);
                    // tex.web §516: quotes delimit parts of a name and are not part of it.
                    return self.tokens_to_plain_text(&exp).replace('"', "");
                }
                TokenKind::Char { ch, .. } => {
                    // Quotes (§516) group a name with spaces and are dropped.
                    let mut quoted = ch == '"';
                    let mut name = String::new();
                    if ch != '"' {
                        name.push(ch);
                    }
                    while let Some(t2) = self.next_expanded_token() {
                        match t2.kind {
                            TokenKind::Char { ch: '"', .. } => quoted = !quoted,
                            TokenKind::Char {
                                cat: CatCode::Space,
                                ch: c2,
                            } if quoted => name.push(c2),
                            TokenKind::Char {
                                cat: CatCode::Space,
                                ..
                            } => break,
                            TokenKind::ControlSeq(id) if id == self.par_cs => {
                                self.back_input(t2);
                                break;
                            }
                            TokenKind::ControlSeq(_) => {
                                self.back_input(t2);
                                break;
                            }
                            TokenKind::Char { ch: c2, .. } => name.push(c2),
                            _ => break,
                        }
                    }
                    return name;
                }
                _ => return String::new(),
            }
        }
        String::new()
    }

    /// Executes a dynamic `\insert <n> \bgroup ... \egroup` group (where the closing `\egroup`
    /// may be produced via `\futurelet` + `\aftergroup\@foot`, as in `plain.tex`'s `\vfootnote`),
    /// collecting emitted footnote text cleanly without leaking internal register assignments.
    pub(in crate::vm) fn capture_dynamic_insert_text(&mut self) -> String {
        // Advance to opening `{` or `\bgroup`
        let base_level = self.eqtb.group_level();
        while let Some(tok) = self.next_expanded_token() {
            if matches!(
                tok.kind,
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                }
            ) {
                continue;
            }
            if self.is_begin_group_token(&tok) {
                self.open_group();
                break;
            }
            return String::new();
        }

        let saved_hmode = self.in_hmode_hint;
        self.in_hmode_hint = true;
        let mut out = String::new();
        let mut safety = 0usize;
        while self.eqtb.group_level() > base_level && safety < 16_384 {
            safety += 1;
            let Some(cmd) = self.next_stomach_command() else {
                break;
            };
            match cmd {
                StomachCommand::Char { ch, .. } => out.push(ch),
                StomachCommand::Space { .. } | StomachCommand::HSkip { .. } => {
                    if !out.ends_with(' ') && !out.is_empty() {
                        out.push(' ');
                    }
                }
                _ => {}
            }
        }
        self.in_hmode_hint = saved_hmode;
        out.trim().to_string()
    }

    pub(in crate::vm) fn tokens_to_write_string(&self, tokens: &[Token]) -> String {
        let raw = self.tokens_to_serialized_tex(tokens);
        self.printable_for_output(&raw)
    }

    /// tex.web §59 print for terminal, log and `\write` files: the `\newlinechar` ends the
    /// line, other unprintable characters (below 32, and 127) appear in `^^` notation (§49).
    pub(in crate::vm) fn printable_for_output(&self, raw: &str) -> String {
        let nlc = self.eqtb.count(CountReg::NEWLINE_CHAR);
        let nl_ch = if (0..=255).contains(&nlc) {
            Some((nlc as u8) as char)
        } else {
            None
        };
        if !raw.chars().any(|c| (c as u32) < 32 || c == '\x7f') && nl_ch.map_or(true, |n| !raw.contains(n)) {
            return raw.to_string();
        }
        let mut out = String::with_capacity(raw.len() + 8);
        for c in raw.chars() {
            if Some(c) == nl_ch {
                out.push('\n');
            } else if (c as u32) < 32 || c == '\x7f' {
                out.push_str("^^");
                out.push(((c as u8) ^ 0x40) as char);
            } else {
                out.push(c);
            }
        }
        out
    }

    /// tex.web §482-§486 read_toks (e-TeX §1761 for `\readline`): lines are read until the
    /// braces balance; an unmatched `}` drops the rest of its line. When the file ends the
    /// stream is closed (so `\ifeof` becomes true only now) and the line read is empty.
    pub(in crate::vm) fn read_toks(&mut self, stream: i32, is_readline: bool, span: SourceSpan) -> Vec<Token> {
        let mut out = Vec::new();
        let mut depth = 0u32;
        loop {
            let line = match usize::try_from(stream).ok().filter(|&s| s < 16) {
                Some(s) => match &mut self.open_in[s] {
                    Some((lines, cur)) => {
                        if *cur < lines.len() {
                            *cur += 1;
                            Some(lines[*cur - 1].clone())
                        } else {
                            self.open_in[s] = None; // §486: a_close; read_open := closed
                            if depth > 0 {
                                let esc = self.escape_prefix_str();
                                self.report(Severity::Error, span, format!("File ended within {esc}read"));
                            }
                            Some(String::new())
                        }
                    }
                    None => None, // terminal input: not available
                },
                None => None,
            };
            let toks = self.tokenize_read_line(line.as_deref(), is_readline, span);
            if is_readline {
                return toks;
            }
            for tok in toks {
                match tok.kind {
                    TokenKind::Char {
                        cat: CatCode::BeginGroup,
                        ..
                    } => depth += 1,
                    TokenKind::Char {
                        cat: CatCode::EndGroup,
                        ..
                    } => {
                        if depth == 0 {
                            break; // §483: an unmatched `}` aborts the line
                        }
                        depth -= 1;
                    }
                    _ => {}
                }
                out.push(tok);
            }
            if depth == 0 || line.is_none() {
                return out;
            }
            if matches!(usize::try_from(stream).ok().filter(|&s| s < 16), Some(s) if self.open_in[s].is_none())
            {
                return out; // the file ended within the read
            }
        }
    }

    pub(in crate::vm) fn tokenize_read_line(
        &mut self,
        line_opt: Option<&str>,
        is_readline: bool,
        span: SourceSpan,
    ) -> Vec<Token> {
        let Some(line) = line_opt else {
            return if is_readline {
                Vec::new()
            } else {
                vec![Token::new(TokenKind::ControlSeq(self.par_cs), span)]
            };
        };
        if is_readline {
            let mut out = Self::str_to_other_tokens(line, span);
            let elc = self.eqtb.count(CountReg::ENDLINE_CHAR);
            if (0..=255).contains(&elc) {
                let ch = (elc as u8) as char;
                let cat = if ch == ' ' {
                    CatCode::Space
                } else {
                    CatCode::Other
                };
                out.push(Token::new(TokenKind::Char { ch, cat }, span));
            }
            return out;
        }
        let mut with_nl = String::from(line);
        with_nl.push('\n');
        let mut frame = InputFrame::from_scantokens(Arc::from(with_nl.as_bytes()), span.line.max(1));
        let mut out = Vec::new();
        while let Some(tok) = frame.next_raw_token(&self.eqtb, self.interner, self.par_cs) {
            out.push(tok);
        }
        out
    }
}
