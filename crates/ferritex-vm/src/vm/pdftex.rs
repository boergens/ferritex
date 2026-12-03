//! pdfTeX extension commands (`\pdfobj`, `\pdfannot`, ...) and convert commands.

use super::*;

impl<'a> TexVm<'a> {
    /// pdfTeX's `scan_pdf_ext_toks`: an expanded general text.
    pub(in crate::vm) fn scan_pdf_ext_toks(&mut self) -> String {
        let raw = self.read_general_box_group();
        let exp = self.expand_token_vec(raw);
        self.tokens_to_write_string(&exp)
    }

    /// A pdfTeX rule specification `[width d] [height d] [depth d]`.
    pub(in crate::vm) fn scan_pdf_rule_spec(&mut self) {
        while self.try_consume_keyword("width")
            || self.try_consume_keyword("height")
            || self.try_consume_keyword("depth")
        {
            let _ = self.read_stream_dimen();
        }
    }

    /// pdfTeX `extension` commands (pdftex.web §1524 ff.), by name. Ferritex writes its own
    /// PDF objects, so the ones that would add raw PDF objects only consume their syntax.
    pub(in crate::vm) fn pdf_extension(&mut self, name: &str) {
        match name {
            "pdfglyphtounicode" => {
                let glyph = self.scan_pdf_ext_toks();
                let uni = self.scan_pdf_ext_toks();
                self.glyph_to_unicode.insert(glyph, uni);
            }
            "pdfsetrandomseed" => {
                let seed = self.read_integer();
                self.rng().init(seed);
            }
            "setlanguage" | "pdfsnapycomp" | "pdfrefobj" => {
                let _ = self.read_integer();
            }
            "pdfsnapy" => {
                let _ = self.read_stream_glue();
            }
            "pdfnobuiltintounicode" => {
                let _ = self.read_font_ident();
            }
            "pdfspacefont" => {
                self.consume_optional_equals();
                let _ = self.read_font_ident();
            }
            "pdffontattr" | "pdfincludechars" => {
                let _ = self.read_font_ident();
                let _ = self.scan_pdf_ext_toks();
            }
            "pdfannot" => {
                if self.try_consume_keyword("reserveobjnum") {
                    return;
                }
                if self.try_consume_keyword("useobjnum") {
                    let _ = self.read_integer();
                }
                self.scan_pdf_rule_spec();
                let _ = self.scan_pdf_ext_toks();
            }
            "pdfobj" => {
                if self.try_consume_keyword("reserveobjnum") {
                    return;
                }
                if self.try_consume_keyword("useobjnum") {
                    let _ = self.read_integer();
                }
                if self.try_consume_keyword("stream") && self.try_consume_keyword("attr") {
                    let _ = self.scan_pdf_ext_toks();
                }
                let _ = self.try_consume_keyword("file");
                let _ = self.scan_pdf_ext_toks();
            }
            "pdfxform" => {
                if self.try_consume_keyword("attr") {
                    let _ = self.scan_pdf_ext_toks();
                }
                if self.try_consume_keyword("resources") {
                    let _ = self.scan_pdf_ext_toks();
                }
                let _ = self.read_integer();
            }
            "pdfrefxform" => {
                self.scan_pdf_rule_spec();
                let _ = self.read_integer();
            }
            "pdfstartthread" | "pdfthread" => {
                self.scan_pdf_rule_spec();
                if self.try_consume_keyword("attr") {
                    let _ = self.scan_pdf_ext_toks();
                }
                if self.try_consume_keyword("num") {
                    let _ = self.read_integer();
                } else if self.try_consume_keyword("name") {
                    let _ = self.scan_pdf_ext_toks();
                }
            }
            // \pdffakespace, \pdfinterwordspaceon/off, \pdfrunninglinkon/off,
            // \pdfsnaprefpoint: whatsits without arguments that do not change the layout.
            _ => {}
        }
    }

    /// pdfTeX `convert` commands (§494–§498), as the text they expand to.
    pub(in crate::vm) fn pdf_convert(&mut self, name: &str, span: SourceSpan) -> String {
        match name {
            "pdfuniformdeviate" => {
                let n = self.read_integer();
                self.rng().unif_rand(n).to_string()
            }
            "pdfnormaldeviate" => self.rng().norm_rand().to_string(),
            "leftmarginkern" | "rightmarginkern" | "pdfinsertht" => {
                let _ = self.read_integer();
                "0.0pt".to_string()
            }
            "pdffontname" => {
                let fk = self.read_font_ident();
                format!("F{}", fk.tfm_id + 1)
            }
            "pdffontobjnum" => {
                let _ = self.read_font_ident();
                "0".to_string()
            }
            "pdffontsize" => {
                let fk = self.read_font_ident();
                format!("{}", fk.size_sp)
            }
            "pdflastmatch" => {
                let _ = self.read_integer();
                "-1->".to_string()
            }
            "pdfmatch" => {
                let _ = self.try_consume_keyword("icase");
                if self.try_consume_keyword("subcount") {
                    let _ = self.read_integer();
                }
                let _ = self.scan_pdf_ext_toks();
                let _ = self.scan_pdf_ext_toks();
                self.report(
                    Severity::Warning,
                    span,
                    "\\pdfmatch (regular expressions) is not supported; it gives -1".to_string(),
                );
                "-1".to_string()
            }
            "pdfpageref" => {
                let _ = self.read_integer();
                "0".to_string()
            }
            "pdfxformname" => {
                let n = self.read_integer();
                format!("Fm{n}")
            }
            "pdfximagebbox" => {
                let _ = self.read_integer();
                let _ = self.read_integer();
                "0.0pt".to_string()
            }
            _ => String::new(),
        }
    }
}
