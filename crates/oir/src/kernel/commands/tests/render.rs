use super::*;

#[test]
fn render_positional_words() {
    assert_eq!(
        render("Fix issue $1 in $2", "12 api"),
        "Fix issue 12 in api"
    );
}

#[test]
fn render_arguments_raw_with_quotes() {
    assert_eq!(
        render("Review: $ARGUMENTS", "a \"b c\""),
        "Review: a \"b c\""
    );
}

#[test]
fn render_quoted_second_word() {
    assert_eq!(render("x $2", "a \"b c\""), "x b c");
    assert_eq!(render("x $2", "a 'b c'"), "x b c");
}

#[test]
fn render_missing_word_is_empty() {
    assert_eq!(render("x=$9.", "a b"), "x=.");
    assert_eq!(render("$1", ""), "");
}

#[test]
fn render_no_placeholder_appends_args() {
    assert_eq!(render("Do it", "now"), "Do it\n\nnow");
}

#[test]
fn render_no_placeholder_no_args_unchanged() {
    assert_eq!(render("Do it", ""), "Do it");
}

#[test]
fn render_dollar_100_expands_dollar_1_then_00() {
    assert_eq!(render("v=$100", "one"), "v=one00");
}

#[test]
fn split_name_and_args() {
    let (name, args) = split("/git:commit  -m wip ");
    assert_eq!(name, "git:commit");
    assert_eq!(args, "-m wip");
    let (n2, a2) = split("plain rest");
    assert_eq!(n2, "plain");
    assert_eq!(a2, "rest");
}
