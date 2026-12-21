//! The system an app was built for, as the facade names it.

use eleganceui::Os;

#[test]
fn the_system_an_app_was_built_for_is_named_by_the_facade() {
    let expected = match std::env::consts::OS {
        "windows" => Os::Windows,
        "macos" => Os::MacOs,
        _ => Os::Linux,
    };

    assert_eq!(Os::current(), expected);
}
