use std::borrow::Cow;

// gpui-base pops alignment only for an HTML node containing just </div>.
// Separate it from the preceding HTML without changing the editor's source.
pub(crate) fn document_text(source: &str) -> Cow<'_, str> {
    if !source.contains("</div>") {
        return Cow::Borrowed(source);
    }

    let mut output = String::new();
    let mut copied = 0;
    let mut offset = 0;
    let mut fence: Option<(char, usize)> = None;
    let mut html = false;
    for line in source.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        let body = line.trim_start_matches(' ');
        let indented = line.len() - body.len() >= 4 || body.starts_with('\t');
        if let Some((marker, length)) = fence {
            let rest = body.trim_start_matches(marker);
            if !indented && body.len() - rest.len() >= length && rest.trim().is_empty() {
                fence = None;
            }
            continue;
        }
        if indented || body.trim().is_empty() {
            html = false;
            continue;
        }
        if let Some(marker @ ('`' | '~')) = body.chars().next() {
            let rest = body.trim_start_matches(marker);
            let length = body.len() - rest.len();
            if length >= 3 && (marker == '~' || !rest.contains('`')) {
                fence = Some((marker, length));
                html = false;
                continue;
            }
        }

        let content = body.trim_end();
        html |= content.starts_with('<') && content != "</div>";
        if html && let Some(prefix) = content.strip_suffix("</div>") {
            let newline = if line.ends_with("\r\n") || source[..start].ends_with("\r\n") { "\r\n" } else { "\n" };
            let split = if prefix.is_empty() { start } else { start + line.len() - body.len() + prefix.len() };
            output.push_str(&source[copied..split]);
            if !prefix.is_empty() {
                output.push_str(newline);
            }
            output.push_str(newline);
            copied = split;
            html = false;
        }
    }
    if copied == 0 {
        return Cow::Borrowed(source);
    }
    output.push_str(&source[copied..]);
    Cow::Owned(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readme_headers_end_before_the_body() {
        for source in [include_str!("../../../../README.md"), include_str!("../../../../README.zh-CN.md")] {
            let preview = document_text(source);
            assert!(preview.contains("</p>\n\n</div>\n\nKith"));
            assert_eq!(preview, source.replacen("</p>\n</div>", "</p>\n\n</div>", 1));
            assert_eq!(document_text(&preview), preview);
        }
    }

    #[test]
    fn preserves_code_and_resumes_after_matching_fence() {
        let code = concat!(
            "````html\n```\n<p>example</p>\n</div>\n````\n\n",
            "~~~html\n<p>example</p></div>\n~~~\n\n",
            "    <p>example</p>\n    </div>\n\n",
            "\t<p>example</p></div>\n\n",
        );
        let source = format!("{code}<p>nav</p>\r\n</div>\r\n\r\nBody");
        assert_eq!(document_text(&source), format!("{code}<p>nav</p>\r\n\r\n</div>\r\n\r\nBody"));
    }

    #[test]
    fn splits_attached_close_but_not_plain_markdown() {
        assert_eq!(document_text("<p>nav</p></div>"), "<p>nav</p>\n\n</div>");
        let plain = "Use `</div>` here.\n\n</div>\n";
        assert!(matches!(document_text(plain), Cow::Borrowed(_)));
    }
}
