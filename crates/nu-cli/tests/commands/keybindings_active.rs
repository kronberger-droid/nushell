use nu_test_support::prelude::*;

#[test]
fn lists_every_edit_mode() -> Result {
    test()
        .run("keybindings active | get mode | uniq")
        .expect_value_eq([
            "emacs",
            "vi_insert",
            "vi_normal",
            "vi_visual",
            "helix_insert",
            "helix_normal",
            "helix_select",
        ])
}

#[test]
fn a_config_entry_shows_the_binding_it_replaced() -> Result {
    test()
        .run(
            "
                $env.config.keybindings ++= [{
                    name: mine
                    modifier: control
                    keycode: char_l
                    mode: emacs
                    event: {send: submit}
                }]
                keybindings active
                | where mode == emacs and modifier == control and keycode == char_l
                | reject mode modifier keycode
                | to nuon
            ",
        )
        .expect_value_eq(
            "[[source, name, event, shadows]; [config, mine, {send: submit}, \
             {source: reedline, name: null, event: {send: clearscreen}}]]",
        )
}

/// The rows are spelled as `$env.config.keybindings` reads them: a config made
/// of every row binds every key to what it was bound to before.
#[test]
fn rows_are_config_entries() -> Result {
    test()
        .run(
            "
                let before = keybindings active | select mode modifier keycode event
                $env.config.keybindings = keybindings active
                | select name modifier keycode mode event
                (keybindings active | select mode modifier keycode event) == $before
            ",
        )
        .expect_value_eq(true)
}
