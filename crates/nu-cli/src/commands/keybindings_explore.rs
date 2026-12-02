use nu_engine::{command_prelude::*, eval_block};
use nu_parser::parse;
use nu_protocol::{
    debugger::WithoutDebug, engine::StateWorkingSet, shell_error::generic::GenericError,
};

/// The TUI itself: `keybindings active`, shown with the `tui` commands.
///
/// It is Nushell and not Rust because the `tui` widgets are composed in
/// Nushell, closures included. It is parsed when the command runs and not with
/// the standard library, so that a shell that never opens it does not pay for it
/// at startup.
const VIEW: &str = include_str!("keybindings_explore.nu");

#[derive(Clone)]
pub struct KeybindingsExplore;

impl Command for KeybindingsExplore {
    fn name(&self) -> &str {
        "keybindings explore"
    }

    fn signature(&self) -> Signature {
        Signature::build(self.name())
            .category(Category::Platform)
            .input_output_types(vec![
                (Type::Nothing, Type::Nothing),
                (Type::Nothing, Type::record()),
            ])
    }

    fn description(&self) -> &str {
        "Explore the keybindings in effect in a TUI."
    }

    fn extra_description(&self) -> &str {
        "Shows what `keybindings active` lists, one tab per edit mode, with the tabs of the current `$env.config.edit_mode` first. Each row is a key, what it does, and who bound it: `reedline`, `nushell`, or your `config`. The pane next to it shows the highlighted binding as an entry of `$env.config.keybindings`, and under `shadows` the binding it replaced.

Press a key combination on the table to find what it is bound to. The keys that move around the TUI itself (arrows, Tab, Enter, Esc, `q`, ...) are not looked up that way: Tab to the search box and type their name, as for any other text to filter by. `[` and `]` switch the edit mode.

Enter returns the highlighted binding as an entry of `$env.config.keybindings`, to rebind or to start a new one from. `q` returns nothing."
    }

    fn search_terms(&self) -> Vec<&str> {
        vec!["reedline", "tui", "shortcut", "hotkey"]
    }

    fn examples(&self) -> Vec<Example<'_>> {
        vec![
            Example {
                description: "Look around",
                example: "keybindings explore",
                result: None,
            },
            Example {
                description: "Put what a key does on another key",
                example: "$env.config.keybindings ++= [(keybindings explore | update keycode char_y)]",
                result: None,
            },
        ]
    }

    fn run(
        &self,
        engine_state: &EngineState,
        stack: &mut Stack,
        call: &Call,
        input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        // The view would otherwise look for an external `tui`.
        if engine_state.find_decl(b"tui run", &[]).is_none() {
            return Err(ShellError::Generic(GenericError::new(
                "`keybindings explore` needs the `tui` commands",
                "this build of Nushell does not have them",
                call.head,
            )));
        }

        // What the view defines goes into a copy of the engine state and of the
        // stack, so none of it is left behind in the session.
        let mut engine_state = engine_state.clone();
        let mut working_set = StateWorkingSet::new(&engine_state);
        let block = parse(
            &mut working_set,
            Some("keybindings explore"),
            VIEW.as_bytes(),
            false,
        );
        let error = working_set
            .parse_errors
            .first()
            .map(ToString::to_string)
            .or_else(|| working_set.compile_errors.first().map(ToString::to_string));
        if let Some(error) = error {
            return Err(ShellError::Generic(GenericError::new_internal(
                "The view of `keybindings explore` can't be read",
                error,
            )));
        }
        let delta = working_set.render();
        engine_state.merge_delta(delta)?;

        eval_block::<WithoutDebug>(&engine_state, &mut stack.clone(), &block, input)
            .map(|data| data.body)
    }
}
