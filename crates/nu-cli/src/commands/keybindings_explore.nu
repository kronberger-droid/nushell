# The view of `keybindings explore`, which parses and runs this file when it is
# called: `keybindings active`, shown with the `tui` commands. Its last value is
# what the command returns.

# A key as it is pressed: `ctrl+r` for `{modifier: control, keycode: char_r}`.
# This is also what `tui table --capture-keys` searches for.
def chord []: record -> string {
    let binding = $in
    $binding.modifier
    | split row '_'
    | where $it != none
    | each { str replace control ctrl }
    | append ($binding.keycode | str replace --regex '^char_' '')
    | str join '+'
}

# An event on one line: its name, then its other fields.
def summary []: any -> string {
    let event = $in
    match ($event | describe --detailed | get type) {
        record => {
            if 'until' in $event {
                $event.until | each { summary } | str join ' | ' | $'until: ($in)'
            } else {
                let fields = $event | transpose field value
                $fields
                | skip 1
                | each {|it| $'($it.field): ($it.value | to nuon)' }
                | prepend $fields.0.value
                | str join ' '
            }
        }
        list | table => ($event | each { summary } | str join ', ')
        _ => ($event | into string)
    }
}

let rows = keybindings active | each {|row|
    $row | insert key ($row | chord) | insert does ($row.event | summary)
}

# One tab per edit mode, those of the current `edit_mode` first.
let edit_mode = $env.config.edit_mode
let modes = $rows.mode | uniq
let modes = ($modes | where {|mode| $mode starts-with $edit_mode }) ++ (
    $modes | where {|mode| not ($mode starts-with $edit_mode) }
)

let chrome = tui label --titlebar 'keybindings'
| tui search --placeholder 'press a key on the table, or tab here to filter'
| tui label --status 'enter: return the binding'
let result = $modes
| reduce --fold $chrome {|mode, ui|
    let table = $rows
    | where mode == $mode
    | tui table --capture-keys --columns [key does source] --column-sizes [18 '1fr' 9]
    let binding = tui preview --title 'binding' {|row|
        $row | select name modifier keycode mode event shadows | to nuon --indent 2
    }
    $ui | tui tab $mode [(tui split --ratio 60 [$table $binding])]
}
| tui run

if $result.action == submit and $result.selected != null {
    $result.selected | select name modifier keycode mode event
}
