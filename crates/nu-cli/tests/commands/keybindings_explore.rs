use nu_test_support::prelude::*;

/// What `keybindings explore` returns after `keys`, without a terminal: its
/// view, with `tui debug` replaying the keys in place of `tui run`.
fn explore(setup: &str, keys: &str) -> String {
    let view = include_str!("../../src/commands/keybindings_explore.nu");
    assert_contains("| tui run\n", view);
    let view = view.replace("| tui run\n", &format!("| tui debug --keys [{keys}]\n"));
    format!("{setup}\ndef view [] {{\n{view}\n}}\nview | to nuon")
}

#[test]
fn a_pressed_key_finds_its_binding_and_enter_returns_it() -> Result {
    test().run(explore("", "ctrl+r enter")).expect_value_eq(
        "{name: history_menu, modifier: control, keycode: char_r, mode: emacs, \
         event: {send: menu, name: history_menu}}",
    )
}

#[test]
fn each_edit_mode_has_a_tab_and_those_of_the_current_one_come_first() -> Result {
    test()
        .run(explore("", "']' ctrl+l enter"))
        .expect_value_eq(
            "{name: null, modifier: control, keycode: char_l, mode: vi_insert, \
             event: {send: clearscreen}}",
        )?;
    test()
        .run(explore("$env.config.edit_mode = 'vi'", "ctrl+l enter"))
        .expect_value_eq(
            "{name: null, modifier: control, keycode: char_l, mode: vi_insert, \
             event: {send: clearscreen}}",
        )
}

#[test]
fn the_search_box_filters_by_text() -> Result {
    test()
        .run(explore("", "shift+tab type:help_menu enter"))
        .expect_value_eq(
            "{name: help_menu, modifier: none, keycode: \"f1\", mode: emacs, \
             event: {send: menu, name: help_menu}}",
        )
}

#[test]
fn quitting_returns_nothing() -> Result {
    test().run(explore("", "q")).expect_value_eq("null")
}
