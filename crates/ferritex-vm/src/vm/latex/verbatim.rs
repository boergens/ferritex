//! `\verb`, `verbatim`, `lstlisting` and `\url` raw readers.

use crate::vm::*;

impl<'a> TexVm<'a> {
    /// Read a URL argument of `\url` / `\path` / `\doi` / `\href` without `%` acting as a comment
    /// when reading directly from an `InputFrame::Source` stream.
    pub(in crate::vm) fn read_verbatim_url_arg(&mut self, allow_any_delim: bool) -> String {
        self.pop_finished_token_frames();
        // If an optional-bracket probe (`try_read_bracket_tokens`) just peeked `{` from the
        // underlying `Source` frame and pushed `Tokens([Space*, '{'])`, rewind back to `{` in
        // `Source` so `%` inside the URL is read verbatim instead of as a TeX comment.
        if self.input_stack.len() >= 2 {
            let rewind_target = match (
                &self.input_stack[self.input_stack.len() - 2],
                self.input_stack.last().unwrap(),
            ) {
                (
                    InputFrame::Source {
                        file_id, bytes, ..
                    },
                    InputFrame::Tokens { tokens, cursor },
                ) => {
                    let rem = &tokens[*cursor..];
                    let non_sp: Vec<&Token> = rem
                        .iter()
                        .filter(|t| {
                            !matches!(
                                t.kind,
                                TokenKind::Char {
                                    cat: CatCode::Space,
                                    ..
                                }
                            )
                        })
                        .collect();
                    if non_sp.len() == 1
                        && matches!(non_sp[0].kind, TokenKind::Char { ch: '{', .. })
                        && non_sp[0].span.file == *file_id
                        && matches!(rem.last(), Some(last) if matches!(last.kind, TokenKind::Char { ch: '{', .. }))
                    {
                        let start = non_sp[0].span.start as usize;
                        if start < bytes.len() && bytes[start] == b'{' {
                            Some((start, non_sp[0].span.line))
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some((brace_pos, brace_line)) = rewind_target {
                self.pop_frame();
                if let Some(InputFrame::Source {
                    pos, line, limit, ..
                }) = self.input_stack.last_mut()
                {
                    *pos = brace_pos;
                    *line = brace_line.max(1);
                    *limit = usize::MAX;
                }
            }
        }
        if let Some(InputFrame::Source {
            bytes,
            pos,
            line,
            state,
            limit,
            ..
        }) = self.input_stack.last_mut()
        {
            let len = bytes.len();
            let mut p = *pos;
            let mut extra_lines = 0u32;
            while p < len && matches!(bytes[p], b' ' | b'\t') {
                p += 1;
            }
            if p < len && bytes[p] == b'*' && allow_any_delim {
                p += 1;
                while p < len && matches!(bytes[p], b' ' | b'\t') {
                    p += 1;
                }
            }
            // Skip `%` line comments and at most one non-comment line break before `{url}`
            let mut saw_plain_nl = false;
            loop {
                while p < len && matches!(bytes[p], b' ' | b'\t') {
                    p += 1;
                }
                if p < len && bytes[p] == b'%' {
                    while p < len && bytes[p] != b'\n' && bytes[p] != b'\r' {
                        p += 1;
                    }
                    if p < len {
                        if bytes[p] == b'\r' && p + 1 < len && bytes[p + 1] == b'\n' {
                            p += 2;
                        } else {
                            p += 1;
                        }
                        extra_lines += 1;
                    }
                    continue;
                }
                if !saw_plain_nl && p < len && matches!(bytes[p], b'\r' | b'\n') {
                    if bytes[p] == b'\r' && p + 1 < len && bytes[p + 1] == b'\n' {
                        p += 2;
                    } else {
                        p += 1;
                    }
                    extra_lines += 1;
                    saw_plain_nl = true;
                    continue;
                }
                break;
            }
            if p < len {
                let open = bytes[p];
                if open == b'{' {
                    p += 1;
                    let start = p;
                    let mut depth = 1i32;
                    while p < len && depth > 0 {
                        let b = bytes[p];
                        p += 1;
                        if b == b'\\' && p < len && matches!(bytes[p], b'{' | b'}' | b'%' | b'\\' | b'#' | b'&' | b'_') {
                            if bytes[p] == b'\n' {
                                extra_lines += 1;
                            }
                            p += 1;
                            continue;
                        }
                        if b == b'\n' {
                            extra_lines += 1;
                        } else if b == b'{' {
                            depth += 1;
                        } else if b == b'}' {
                            depth -= 1;
                        }
                    }
                    let end = p.saturating_sub(1).max(start);
                    *pos = p;
                    *line += extra_lines;
                    *state = ScannerState::MidLine;
                    *limit = usize::MAX;
                    let raw = String::from_utf8_lossy(&bytes[start..end]);
                    return raw
                        .replace("\\%", "%")
                        .replace("\\#", "#")
                        .replace("\\_", "_")
                        .replace("\\&", "&")
                        .replace("\\~", "~");
                } else if allow_any_delim && !open.is_ascii_alphanumeric() && open != b'\\' && open != b'%' {
                    p += 1;
                    let start = p;
                    while p < len && bytes[p] != open && bytes[p] != b'\n' && bytes[p] != b'\r' {
                        p += 1;
                    }
                    let end = p;
                    if p < len && bytes[p] == open {
                        p += 1;
                    }
                    *pos = p;
                    *line += extra_lines;
                    *state = ScannerState::MidLine;
                    *limit = usize::MAX;
                    return String::from_utf8_lossy(&bytes[start..end]).into_owned();
                }
            }
        }
        self.read_braced_or_word_text()
    }

    /// Reads raw inline `\verb*<d>...<d>` or `\lstinline<d>...<d>` / `\lstinline{...}` directly
    /// from the top `InputFrame::Source` byte stream so `# % $ _ & { } \` never trigger catcodes!
    pub(in crate::vm) fn read_raw_verb_inline(&mut self, allow_braces: bool) -> String {
        self.pop_finished_token_frames();
        if let Some(InputFrame::Source {
            bytes,
            pos,
            line,
            state,
            ..
        }) = self.input_stack.last_mut()
        {
            let len = bytes.len();
            while *pos < len && (bytes[*pos] == b' ' || bytes[*pos] == b'\t') {
                *pos += 1;
            }
            let show_spaces = if *pos < len && bytes[*pos] == b'*' {
                *pos += 1;
                true
            } else {
                false
            };
            while *pos < len && (bytes[*pos] == b' ' || bytes[*pos] == b'\t') {
                *pos += 1;
            }
            if *pos >= len {
                return String::new();
            }
            let delim = bytes[*pos];
            *pos += 1;
            let start = *pos;
            if allow_braces && delim == b'{' {
                let mut depth = 1i32;
                while *pos < len && depth > 0 {
                    let b = bytes[*pos];
                    *pos += 1;
                    if b == b'\n' {
                        *line += 1;
                    } else if b == b'{' {
                        depth += 1;
                    } else if b == b'}' {
                        depth -= 1;
                    }
                }
                let end = (*pos).saturating_sub(1).max(start);
                *state = ScannerState::MidLine;
                return String::from_utf8_lossy(&bytes[start..end]).into_owned();
            } else {
                while *pos < len && bytes[*pos] != delim {
                    if bytes[*pos] == b'\n' {
                        *line += 1;
                    }
                    *pos += 1;
                }
                let end = *pos;
                if *pos < len && bytes[*pos] == delim {
                    *pos += 1;
                }
                *state = ScannerState::MidLine;
                let mut s = String::from_utf8_lossy(&bytes[start..end]).into_owned();
                if show_spaces {
                    s = s.replace(' ', "\u{2423}");
                }
                return s;
            }
        }

        // Token-frame fallback (e.g. `\verb` inside a macro or table cell)
        let Some(first) = self.next_raw_token() else {
            return String::new();
        };
        if allow_braces && self.is_begin_group_token(&first) {
            let grp = self.read_balanced_group_already_opened();
            return self.tokens_to_serialized_tex(&grp);
        }
        let delim_kind = first.kind;
        let mut collected = Vec::new();
        while let Some(t) = self.next_raw_token() {
            if t.kind == delim_kind {
                break;
            }
            collected.push(t);
        }
        self.tokens_to_serialized_tex(&collected)
    }

    /// Reads optional raw `[...]` options immediately following `\begin{lstlisting}` or `\lstinline`
    /// without letting `%` or `#` inside `caption={...}` break scanning.
    pub(in crate::vm) fn try_read_raw_lstlisting_brackets(&mut self) -> Option<String> {
        self.pop_finished_token_frames();
        if let Some(InputFrame::Source {
            bytes,
            pos,
            line,
            state,
            limit,
            ..
        }) = self.input_stack.last_mut()
        {
            let len = bytes.len();
            let saved_pos = *pos;
            while *pos < len && (bytes[*pos] == b' ' || bytes[*pos] == b'\t') {
                *pos += 1;
            }
            if *pos < len && bytes[*pos] == b'[' {
                *pos += 1;
                let start = *pos;
                let mut brace_depth = 0i32;
                while *pos < len {
                    let b = bytes[*pos];
                    *pos += 1;
                    if b == b'\n' {
                        *line += 1;
                    } else if b == b'{' {
                        brace_depth += 1;
                    } else if b == b'}' {
                        brace_depth = (brace_depth - 1).max(0);
                    } else if b == b']' && brace_depth == 0 {
                        let end = *pos - 1;
                        *state = ScannerState::MidLine;
                        *limit = usize::MAX;
                        return Some(String::from_utf8_lossy(&bytes[start..end]).into_owned());
                    }
                }
                *limit = usize::MAX;
                return Some(String::from_utf8_lossy(&bytes[start..*pos]).into_owned());
            } else {
                *pos = saved_pos;
                return None;
            }
        }
        self.try_read_bracket_tokens()
            .map(|t| self.tokens_to_serialized_tex(&t))
    }

    pub(in crate::vm) fn parse_lstlisting_options(&self, opts: &str) -> (Option<String>, Option<String>, bool) {
        let mut caption = None;
        let mut label = None;
        let mut line_numbers = false;

        let mut items = Vec::new();
        let mut cur = String::new();
        let mut depth = 0i32;
        for ch in opts.chars() {
            match ch {
                '{' => {
                    depth += 1;
                    cur.push(ch);
                }
                '}' => {
                    depth = (depth - 1).max(0);
                    cur.push(ch);
                }
                ',' if depth == 0 => {
                    items.push(core::mem::take(&mut cur));
                }
                _ => cur.push(ch),
            }
        }
        if !cur.trim().is_empty() {
            items.push(cur);
        }

        for kv in items {
            if let Some((k_raw, v_raw)) = kv.split_once('=') {
                let k = k_raw.trim();
                let v = v_raw.trim().trim_matches(|c| c == '{' || c == '}').trim();
                match k {
                    "caption" | "title" => {
                        if !v.is_empty() {
                            caption = Some(v.to_string());
                        }
                    }
                    "label" => {
                        if !v.is_empty() {
                            label = Some(v.to_string());
                        }
                    }
                    "numbers" => {
                        line_numbers = v != "none" && v != "false";
                    }
                    _ => {}
                }
            } else if kv.trim() == "linenos" {
                line_numbers = true;
            }
        }
        (caption, label, line_numbers)
    }

    /// Scans `\begin{verbatim}...\end{verbatim}` or `\begin{lstlisting}...\end{lstlisting}` raw bytes
    /// directly from the source frame so `# % $ _ & { } \` and leading spaces are preserved intact.
    pub(in crate::vm) fn read_raw_verbatim_env(&mut self, env_name: &str) -> Vec<String> {
        self.pop_finished_token_frames();
        let end_tag = format!("\\end{{{env_name}}}");
        if let Some(InputFrame::Source {
            bytes,
            pos,
            line,
            state,
            ..
        }) = self.input_stack.last_mut()
        {
            let start = *pos;
            let tail = &bytes[start..];
            let needle = end_tag.as_bytes();
            let rel_end = tail
                .windows(needle.len())
                .position(|w| w == needle)
                .unwrap_or(tail.len());
            let body_bytes = &tail[..rel_end];
            let new_pos = (start + rel_end + needle.len()).min(bytes.len());
            let nl_count = bytes[start..new_pos].iter().filter(|&&b| b == b'\n').count() as u32;
            *pos = new_pos;
            *line += nl_count;
            *state = ScannerState::SkipBlanks;

            let raw_str = String::from_utf8_lossy(body_bytes);
            let mut lines: Vec<String> = raw_str
                .split('\n')
                .map(|l| l.trim_end_matches('\r').replace('\t', "    "))
                .collect();
            if lines.first().map_or(false, |l| l.trim().is_empty()) {
                lines.remove(0);
            }
            if lines.last().map_or(false, |l| l.trim().is_empty()) {
                lines.pop();
            }
            return lines;
        }

        // Token-frame fallback
        let mut raw_toks = Vec::new();
        while let Some(t) = self.next_raw_token() {
            if let TokenKind::ControlSeq(id) = t.kind {
                if self.interner.resolve(id) == "end" {
                    let sub = self.read_braced_or_word_text();
                    if sub.trim() == env_name {
                        break;
                    }
                }
            }
            raw_toks.push(t);
        }
        self.tokens_to_serialized_tex(&raw_toks)
            .lines()
            .map(|l| l.to_string())
            .collect()
    }
}
