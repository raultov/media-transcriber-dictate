//! Puts dictated text into a client's prompt draft.
//!
//! Terminal clients open the draft in `VISUAL` or `EDITOR`: they write it to
//! a file, run the editor with that file as its last argument, and take the
//! file back when it exits with status 0. `media-dictate insert` stands in
//! for the editor and only appends the dictated text, so what the user had
//! written is kept byte for byte and nothing is sent. The OpenCode plugin
//! worked like this up to 0.1.1; it writes into the prompt itself now.

use std::path::Path;

use crate::error::DictateError;

/// `draft` with `text` appended, separated by a space unless the draft is
/// empty or already ends in whitespace. The text is trimmed; empty text
/// leaves the draft as it is.
pub fn append(draft: &[u8], text: &str) -> Vec<u8> {
    let text = text.trim();
    let mut out = draft.to_vec();
    if text.is_empty() {
        return out;
    }
    if draft.last().is_some_and(|b| !b.is_ascii_whitespace()) {
        out.push(b' ');
    }
    out.extend_from_slice(text.as_bytes());
    out
}

/// Appends the text in `text_file` to the draft in `draft_file`, then
/// deletes `text_file` so the dictation does not stay on disk.
///
/// The client keeps its draft unless this returns successfully, so every
/// failure leaves the draft as it was.
pub fn insert_file(text_file: &Path, draft_file: &Path) -> Result<(), DictateError> {
    let text = std::fs::read_to_string(text_file).map_err(|e| {
        DictateError::InvalidInput(format!("Cannot read the text to insert {text_file:?}: {e}"))
    })?;
    let draft = std::fs::read(draft_file).map_err(|e| {
        DictateError::InvalidInput(format!("Cannot read the draft {draft_file:?}: {e}"))
    })?;
    std::fs::write(draft_file, append(&draft, &text))?;
    std::fs::remove_file(text_file)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn appended(draft: &str, text: &str) -> String {
        String::from_utf8(append(draft.as_bytes(), text)).unwrap()
    }

    #[test]
    fn test_append_to_an_empty_draft() {
        assert_eq!(
            appended("", " Revisa el componente. "),
            "Revisa el componente."
        );
    }

    #[test]
    fn test_append_adds_a_space_only_when_needed() {
        assert_eq!(appended("Revisa", "el componente"), "Revisa el componente");
        assert_eq!(appended("Revisa ", "el componente"), "Revisa el componente");
        assert_eq!(
            appended("Revisa\n", "el componente"),
            "Revisa\nel componente"
        );
    }

    #[test]
    fn test_append_keeps_the_draft_byte_for_byte() {
        let draft = "```rust\nfn main() {}\n```\n¿Qué hace esto?\r\n\t";
        assert_eq!(appended(draft, "Explícalo."), format!("{draft}Explícalo."));
    }

    #[test]
    fn test_empty_text_leaves_the_draft_unchanged() {
        assert_eq!(appended("Revisa", "  \n "), "Revisa");
        assert_eq!(appended("", ""), "");
    }

    #[test]
    fn test_insert_file_appends_and_deletes_the_text() {
        let dir = tempfile::tempdir().unwrap();
        let (text, draft) = (dir.path().join("text.txt"), dir.path().join("draft.md"));
        std::fs::write(&text, "el componente de React\n").unwrap();
        std::fs::write(&draft, "Revisa").unwrap();
        insert_file(&text, &draft).unwrap();
        assert_eq!(
            std::fs::read_to_string(&draft).unwrap(),
            "Revisa el componente de React"
        );
        assert!(!text.exists(), "the dictated text must not stay on disk");
    }

    #[test]
    fn test_insert_file_failures_leave_the_draft_alone() {
        let dir = tempfile::tempdir().unwrap();
        let draft = dir.path().join("draft.md");
        std::fs::write(&draft, "Revisa").unwrap();
        let err = insert_file(&dir.path().join("missing.txt"), &draft).unwrap_err();
        assert_eq!(err.exit(), crate::error::Exit::InvalidInput);
        assert_eq!(std::fs::read_to_string(&draft).unwrap(), "Revisa");
    }
}
