use crate::reedline_config::active_keybindings;
use nu_engine::command_prelude::*;

#[derive(Clone)]
pub struct KeybindingsActive;

impl Command for KeybindingsActive {
    fn name(&self) -> &str {
        "keybindings active"
    }

    fn signature(&self) -> Signature {
        Signature::build(self.name())
            .category(Category::Platform)
            .input_output_types(vec![(Type::Nothing, Type::table())])
    }

    fn description(&self) -> &str {
        "List the keybindings in effect and where each comes from."
    }

    fn extra_description(&self) -> &str {
        "One row per edit mode and key, for every mode and not only the current `$env.config.edit_mode`. `modifier`, `keycode`, `mode` and `event` are spelled as an entry of `$env.config.keybindings` spells them, so a row can be copied into a config.

`source` says who bound the key: `reedline` for the line editor's own bindings, `nushell` for the entries Nushell adds by default, `config` for any other entry of `$env.config.keybindings`, whose `name` is shown too. `shadows` holds the binding that this one replaced, if any. A key that the config unbinds is not listed.

The vi and helix normal modes read most of their commands (such as `dw`) with a parser of their own. Only the keys bound in their tables are listed."
    }

    fn examples(&self) -> Vec<Example<'_>> {
        vec![
            Example {
                description: "List the keybindings of emacs mode",
                example: "keybindings active | where mode == emacs",
                result: None,
            },
            Example {
                description: "Find out what ctrl-r does",
                example: "keybindings active | where modifier == control and keycode == char_r",
                result: None,
            },
            Example {
                description: "List the bindings of reedline that the config replaces",
                example: "keybindings active | where shadows != null",
                result: None,
            },
        ]
    }

    fn run(
        &self,
        engine_state: &EngineState,
        stack: &mut Stack,
        call: &Call,
        _input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        let config = stack.get_config(engine_state);
        let rows = active_keybindings(&config, call.head)?;

        Ok(Value::list(rows, call.head).into_pipeline_data())
    }
}
