use super::*;

#[test]
fn a_question_about_the_canvas_carries_no_terminal_control_or_hidden_character() {
    let key = "/work/plan\u{1b}[2J.md";
    let words = " round\neach\u{1b}[2J \u{202e}line\r\u{200b}";
    let asked = question("/work", key, "", words);
    assert_eq!(asked, "About plan\\u{1B}[2J.md: \"round each [2J line\" ");
    assert_eq!(
        question("/work", "browser", "", "\u{7}"),
        "About the shared browser: "
    );
    assert_eq!(
        question("/work", "screen", "", ""),
        "About the screen of this computer: "
    );
    let long = question(
        "",
        "browser",
        "https://example.com/a\nb",
        &"é ".repeat(2000),
    );
    assert!(long.starts_with("About https://example.com/a\\u{A}b: \"é é"));
    assert_eq!(long.chars().filter(|letter| *letter == 'é').count(), 300);
    assert!(!long.chars().any(crate::text::is_hidden));
}
