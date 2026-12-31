//! The theme named in the configuration.

use super::testing::TestApp;

#[test]
fn an_unknown_theme_is_told_and_the_terminals_colors_stay() {
    let mut test = TestApp::new((120, 40), &[]);
    let before = test.app.theme.accent;
    test.app.choose_theme();
    assert!(test.app.toasts.is_empty(), "the terminal's colors are the default");
    test.app.options.config.ui.theme = "nowhere".into();
    test.app.choose_theme();
    let told: Vec<_> = test.app.toasts.iter().map(|toast| toast.message.as_str()).collect();
    assert_eq!(told, ["There is no theme “nowhere”; floon uses your terminal's colors"]);
    assert_eq!(test.app.theme.accent, before);
}
