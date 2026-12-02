//! The keybindings in effect, read back out of reedline's terms.
//!
//! `create_keybindings` lays `$env.config.keybindings` over reedline's own
//! tables and keeps only the result. This module does the same fold but keeps
//! track of where each binding comes from and what it replaced, and writes every
//! event the way `$env.config.keybindings` spells it, so a binding that is shown
//! can be copied into a config as it is.

use super::{KeybindingTables, edit_from_record, mode_name, resolve_keybinding};
use crossterm::event::{KeyCode, KeyModifiers};
use nu_protocol::{
    Config, EditModeName, ParsedKeybinding, Record, ShellError, Span, Value, record,
};
use reedline::{
    Direction, EditCommand, EditCommandDiscriminants, FindStop, Granularity, MotionTarget,
    PromptEditMode, PromptHelixMode, PromptViMode, ReedlineEvent, ReedlineEventDiscriminants,
    TextObject, TextObjectBracket, TextObjectQuote, TextObjectScope, TextObjectType, WordEdge,
    WordKind,
};
use std::collections::HashMap;

/// Every mode with a keybinding table, in the order they are listed.
const MODES: [EditModeName; 7] = [
    EditModeName::Emacs,
    EditModeName::ViInsert,
    EditModeName::ViNormal,
    EditModeName::ViVisual,
    EditModeName::HelixInsert,
    EditModeName::HelixNormal,
    EditModeName::HelixSelect,
];

/// Who bound a key.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    /// One of reedline's own bindings for the mode.
    Reedline,
    /// An entry of `$env.config.keybindings` that Nushell ships as a default.
    Nushell,
    /// Any other entry of `$env.config.keybindings`.
    Config,
}

impl Source {
    fn name(self) -> &'static str {
        match self {
            Source::Reedline => "reedline",
            Source::Nushell => "nushell",
            Source::Config => "config",
        }
    }
}

/// What a key does and who said so.
struct Binding {
    source: Source,
    /// The `name` of the config entry, which reedline's own bindings lack.
    name: Option<Value>,
    event: ReedlineEvent,
}

impl Binding {
    /// The `source`, `name` and `event` columns of this binding.
    fn columns(&self, config: &Config, span: Span) -> Record {
        record! {
            "source" => Value::string(self.source.name(), span),
            "name" => self.name.clone().unwrap_or(Value::nothing(span)),
            "event" => event_to_value(&self.event, config, span)
                // No config spelling: show what reedline calls it.
                .unwrap_or_else(|| Value::string(format!("{:?}", self.event), span)),
        }
    }
}

/// A key of one mode: the binding in effect and the one it replaced, if any.
struct ActiveBinding {
    binding: Binding,
    shadows: Option<Binding>,
}

/// The keybindings in effect for every edit mode, one row per mode and key,
/// sorted by mode, then key.
///
/// Each row has the `mode`, `modifier`, `keycode` and `event` of a
/// `$env.config.keybindings` entry, the `name` of the entry it comes from, its
/// `source` (`reedline`, `nushell` or `config`) and, under `shadows`, the
/// binding it replaced. A key that the config unbinds has no row.
pub(crate) fn active_keybindings(config: &Config, span: Span) -> Result<Vec<Value>, ShellError> {
    let mut tables = KeybindingTables::reedline_defaults();
    let mut active: HashMap<(&str, KeyModifiers, KeyCode), ActiveBinding> = HashMap::new();

    for mode in MODES {
        let bindings = tables.table_mut(mode).get_keybindings();
        active.extend(bindings.iter().map(|(key, event)| {
            let binding = Binding {
                source: Source::Reedline,
                name: None,
                event: event.clone(),
            };
            let active = ActiveBinding {
                binding,
                shadows: None,
            };
            ((mode_name(mode), key.modifier, key.key_code), active)
        }));
    }

    let nushell_defaults = Config::default().keybindings;
    for keybinding in &config.keybindings {
        let Some(resolved) = resolve_keybinding(keybinding, config)? else {
            continue;
        };
        let source = if nushell_defaults
            .iter()
            .any(|default| same_entry(default, keybinding))
        {
            Source::Nushell
        } else {
            Source::Config
        };

        for mode in resolved.modes {
            let key = (mode_name(mode), resolved.modifier, resolved.key_code);
            let shadows = active.remove(&key).map(|active| active.binding);
            if let Some(event) = &resolved.event {
                let binding = Binding {
                    source,
                    name: keybinding.name.clone(),
                    event: event.clone(),
                };
                active.insert(key, ActiveBinding { binding, shadows });
            }
        }
    }

    let mut rows: Vec<_> = active
        .into_iter()
        .map(|((mode, modifier, key_code), active)| {
            let mode_index = MODES.iter().position(|other| mode_name(*other) == mode);
            let (modifier, keycode) = (modifier_name(modifier), key_code_name(key_code));

            let mut row = record! {
                "mode" => Value::string(mode, span),
                "modifier" => Value::string(&modifier, span),
                "keycode" => Value::string(&keycode, span),
            };
            row.extend(active.binding.columns(config, span));
            row.push(
                "shadows",
                match &active.shadows {
                    Some(shadowed) => Value::record(shadowed.columns(config, span), span),
                    None => Value::nothing(span),
                },
            );
            ((mode_index, keycode, modifier), Value::record(row, span))
        })
        .collect();
    rows.sort_by(|(left, _), (right, _)| left.cmp(right));

    Ok(rows.into_iter().map(|(_, row)| row).collect())
}

/// Whether two config entries are the same entry, as far as a user can tell.
fn same_entry(left: &ParsedKeybinding, right: &ParsedKeybinding) -> bool {
    left.name == right.name
        && left.modifier == right.modifier
        && left.keycode == right.keycode
        && left.mode == right.mode
        && left.event == right.event
}

/// The modifiers of a key as a keybinding's `modifier` spells them.
fn modifier_name(modifiers: KeyModifiers) -> String {
    let names: Vec<_> = [
        (KeyModifiers::CONTROL, "control"),
        (KeyModifiers::ALT, "alt"),
        (KeyModifiers::SHIFT, "shift"),
        (KeyModifiers::SUPER, "super"),
        (KeyModifiers::HYPER, "hyper"),
        (KeyModifiers::META, "meta"),
    ]
    .into_iter()
    .filter(|(modifier, _)| modifiers.contains(*modifier))
    .map(|(_, name)| name)
    .collect();

    if names.is_empty() {
        "none".into()
    } else {
        names.join("_")
    }
}

/// A key as a keybinding's `keycode` spells it.
///
/// A key the config cannot name is shown as crossterm calls it.
fn key_code_name(code: KeyCode) -> String {
    match code {
        KeyCode::Backspace => "backspace".into(),
        KeyCode::Enter => "enter".into(),
        KeyCode::Down => "down".into(),
        KeyCode::Up => "up".into(),
        KeyCode::Left => "left".into(),
        KeyCode::Right => "right".into(),
        KeyCode::Home => "home".into(),
        KeyCode::End => "end".into(),
        KeyCode::PageUp => "pageup".into(),
        KeyCode::PageDown => "pagedown".into(),
        KeyCode::Tab => "tab".into(),
        KeyCode::BackTab => "backtab".into(),
        KeyCode::Delete => "delete".into(),
        KeyCode::Insert => "insert".into(),
        KeyCode::F(number) => format!("f{number}"),
        KeyCode::Char(' ') => "space".into(),
        // `char_<char>` is read in lowercase, so only the code point can name
        // an uppercase character.
        KeyCode::Char(char) if char.is_uppercase() => format!("char_u{:x}", u32::from(char)),
        KeyCode::Char(char) => format!("char_{char}"),
        KeyCode::Null => "null".into(),
        KeyCode::Esc => "esc".into(),
        other => format!("{other:?}"),
    }
}

/// An event as the `event` of a `$env.config.keybindings` entry spells it, the
/// inverse of [`parse_event`].
///
/// `None` for an event that a config cannot ask for.
pub(super) fn event_to_value(event: &ReedlineEvent, config: &Config, span: Span) -> Option<Value> {
    let str = |text: &str| Value::string(text, span);
    let list = |events: &[ReedlineEvent]| {
        events
            .iter()
            .map(|event| event_to_value(event, config, span))
            .collect::<Option<Vec<_>>>()
            .map(|events| Value::list(events, span))
    };
    let send = |fields: Record| {
        let name = format!("{:?}", ReedlineEventDiscriminants::from(event));
        let mut record = record! { "send" => str(&name.to_ascii_lowercase()) };
        record.extend(fields);
        Some(Value::record(record, span))
    };

    match event {
        ReedlineEvent::Edit(edits) => {
            let mut edits = edits
                .iter()
                .map(|edit| {
                    edit_to_record(edit, config, span).map(|edit| Value::record(edit, span))
                })
                .collect::<Option<Vec<_>>>()?;
            // An entry takes one edit, so several are a list of entries, which
            // runs them in the same order.
            Some(if edits.len() == 1 {
                edits.remove(0)
            } else {
                Value::list(edits, span)
            })
        }
        ReedlineEvent::Multiple(events) => list(events),
        ReedlineEvent::UntilFound(events) => {
            Some(Value::record(record! { "until" => list(events)? }, span))
        }
        ReedlineEvent::Menu(name) => send(record! { "name" => str(name) }),
        ReedlineEvent::ExecuteHostCommand(command) => send(record! { "cmd" => str(command) }),
        ReedlineEvent::SwitchMode(mode) => send(record! { "mode" => str(switch_mode_name(mode)?) }),
        ReedlineEvent::Mouse { .. } | ReedlineEvent::Resize(..) => None,
        ReedlineEvent::None
        | ReedlineEvent::HistoryHintComplete
        | ReedlineEvent::HistoryHintWordComplete
        | ReedlineEvent::CtrlD
        | ReedlineEvent::CtrlC
        | ReedlineEvent::ClearScreen
        | ReedlineEvent::ClearScrollback
        | ReedlineEvent::Enter
        | ReedlineEvent::Submit
        | ReedlineEvent::SubmitOrNewline
        | ReedlineEvent::Esc
        | ReedlineEvent::Repaint
        | ReedlineEvent::PreviousHistory
        | ReedlineEvent::Up
        | ReedlineEvent::Down
        | ReedlineEvent::Right
        | ReedlineEvent::Left
        | ReedlineEvent::ToStart
        | ReedlineEvent::ToEnd
        | ReedlineEvent::NextHistory
        | ReedlineEvent::FirstHistory
        | ReedlineEvent::LeaveHistory
        | ReedlineEvent::SearchHistory
        | ReedlineEvent::MenuAccept
        | ReedlineEvent::MenuNext
        | ReedlineEvent::MenuPrevious
        | ReedlineEvent::MenuUp
        | ReedlineEvent::MenuDown
        | ReedlineEvent::MenuLeft
        | ReedlineEvent::MenuRight
        | ReedlineEvent::MenuPageNext
        | ReedlineEvent::MenuPagePrevious
        | ReedlineEvent::OpenEditor => send(Record::new()),
    }
}

/// The target of a `SwitchMode` event as its `mode` names it.
fn switch_mode_name(mode: &PromptEditMode) -> Option<&'static str> {
    Some(mode_name(match mode {
        PromptEditMode::Emacs => EditModeName::Emacs,
        PromptEditMode::Vi(PromptViMode::Insert) => EditModeName::ViInsert,
        PromptEditMode::Vi(PromptViMode::Normal) => EditModeName::ViNormal,
        PromptEditMode::Vi(PromptViMode::Visual) => EditModeName::ViVisual,
        PromptEditMode::Helix(PromptHelixMode::Insert) => EditModeName::HelixInsert,
        PromptEditMode::Helix(PromptHelixMode::Normal) => EditModeName::HelixNormal,
        PromptEditMode::Helix(PromptHelixMode::Select) => EditModeName::HelixSelect,
        PromptEditMode::Default | PromptEditMode::Custom(_) => return None,
    }))
}

/// An edit command as an `{ edit: ... }` entry spells it, the inverse of
/// [`edit_from_record`].
///
/// Optional fields are left out at their default. `None` for a command a config
/// cannot ask for.
fn edit_to_record(edit: &EditCommand, config: &Config, span: Span) -> Option<Record> {
    use EditCommand as EC;
    let str = |text: &str| Value::string(text, span);
    let char = |char: &char| Value::string(char.to_string(), span);
    let name = format!("{:?}", EditCommandDiscriminants::from(edit)).to_ascii_lowercase();
    let mut record = record! { "edit" => str(&name) };

    match edit {
        EC::MoveToStart { select }
        | EC::MoveToLineStart { select }
        | EC::MoveToLineNonBlankStart { select }
        | EC::MoveToEnd { select }
        | EC::MoveToLineEnd { select }
        | EC::MoveLineUp { select }
        | EC::MoveLineDown { select }
        | EC::MoveLeft { select }
        | EC::MoveRight { select }
        | EC::MoveWordLeft { select }
        | EC::MoveBigWordLeft { select }
        | EC::MoveWordRight { select }
        | EC::MoveWordRightStart { select }
        | EC::MoveBigWordRightStart { select }
        | EC::MoveBigWordRightEnd { select } => push_select(&mut record, *select, span),
        EC::MoveToPosition { position, select } => {
            record.push("value", Value::int(i64::try_from(*position).ok()?, span));
            push_select(&mut record, *select, span);
        }
        EC::MoveRightUntil { c, select }
        | EC::MoveRightBefore { c, select }
        | EC::MoveLeftUntil { c, select }
        | EC::MoveLeftBefore { c, select } => {
            record.push("value", char(c));
            push_select(&mut record, *select, span);
        }
        EC::InsertChar(c)
        | EC::ReplaceChar(c)
        | EC::CutRightUntil(c)
        | EC::CutRightBefore(c)
        | EC::CutLeftUntil(c)
        | EC::CutLeftBefore(c)
        | EC::CopyRightUntil(c)
        | EC::CopyRightBefore(c)
        | EC::CopyLeftUntil(c)
        | EC::CopyLeftBefore(c) => record.push("value", char(c)),
        EC::InsertString(string) => record.push("value", str(string)),
        EC::InsertPair { open, close } | EC::BackspacePair { open, close } => {
            record.push("open", char(open));
            record.push("close", char(close));
        }
        EC::CutFromStartLinewise { leave_blank_line }
        | EC::CutToEndLinewise { leave_blank_line } => {
            record.push("keep_line", Value::bool(*leave_blank_line, span));
        }
        EC::Move(target) | EC::Extend(target) | EC::Select(target) | EC::Erase(target) => {
            push_motion_target(&mut record, target, span)?;
        }
        EC::Cut {
            target,
            granularity,
        }
        | EC::Copy {
            target,
            granularity,
        }
        | EC::Change {
            target,
            granularity,
        } => {
            push_motion_target(&mut record, target, span)?;
            push_granularity(&mut record, *granularity, span);
        }
        EC::CutSelection { granularity } => push_granularity(&mut record, *granularity, span),
        EC::CollapseSelection(direction) => {
            record.push("direction", str(direction_name(*direction)));
        }
        EC::PasteAtSelectionEdge { direction, count } => {
            record.push("direction", str(direction_name(*direction)));
            if *count != 1 {
                record.push("count", Value::int(i64::try_from(*count).ok()?, span));
            }
        }
        EC::SelectTextObject(text_object)
        | EC::CutTextObject { text_object }
        | EC::CopyTextObject { text_object } => {
            let TextObject {
                scope,
                object_type,
                check_next,
            } = text_object;
            let scope = match scope {
                TextObjectScope::Inner => "inner",
                TextObjectScope::Around => "around",
            };
            record.push("scope", str(scope));
            record.push("object_type", object_type_value(object_type, span));
            if !check_next {
                record.push("check_next", Value::bool(false, span));
            }
        }
        EC::AddTextObject { text_object } | EC::RemoveTextObject { text_object } => {
            record.push("object_type", object_type_value(text_object, span));
        }
        EC::ReplaceTextObject { old, new } => {
            record.push("old", object_type_value(old, span));
            record.push("new", object_type_value(new, span));
        }
        // `EditCommand` is non-exhaustive, so the commands without fields are
        // not listed. The name alone spells one of them, and it spells nothing
        // else: not a command reedline has since given fields, and not one that
        // a config cannot ask for.
        _ => {
            let read_back = edit_from_record(&name, &record, config, span).ok()?;
            (read_back == *edit).then_some(())?;
        }
    }

    Some(record)
}

/// `select` is optional and off unless given.
fn push_select(record: &mut Record, select: bool, span: Span) {
    if select {
        record.push("select", Value::bool(true, span));
    }
}

/// `granularity` is optional and char-wise unless given.
fn push_granularity(record: &mut Record, granularity: Granularity, span: Span) {
    if granularity == Granularity::LineWise {
        record.push("granularity", Value::string("linewise", span));
    }
}

fn direction_name(direction: Direction) -> &'static str {
    match direction {
        Direction::Forward => "forward",
        Direction::Backward => "backward",
    }
}

/// The fields of a motion, the inverse of `parse_motion_target`.
///
/// `None` for a motion that `parse_motion_target` does not read.
fn push_motion_target(record: &mut Record, target: &MotionTarget, span: Span) -> Option<()> {
    let mut push = |field: &str, value: &str| record.push(field, Value::string(value, span));

    match target {
        MotionTarget::Grapheme(direction) => {
            push("motion", "grapheme");
            push("direction", direction_name(*direction));
        }
        MotionTarget::Word {
            kind,
            edge,
            direction,
        } => {
            push("motion", "word");
            push(
                "word_kind",
                match kind {
                    WordKind::Word => "word",
                    WordKind::LongWord => "longword",
                    WordKind::Unicode => return None,
                },
            );
            push(
                "edge",
                match edge {
                    WordEdge::Start => "start",
                    WordEdge::End => "end",
                },
            );
            push("direction", direction_name(*direction));
        }
        MotionTarget::LineEdge(direction) => {
            push("motion", "lineedge");
            push("direction", direction_name(*direction));
        }
        MotionTarget::BufferEdge(direction) => {
            push("motion", "bufferedge");
            push("direction", direction_name(*direction));
        }
        MotionTarget::Line(direction) => {
            push("motion", "line");
            push("direction", direction_name(*direction));
        }
        MotionTarget::Find {
            ch,
            direction,
            stop,
        } => {
            push("motion", "find");
            push("char", &ch.to_string());
            push("direction", direction_name(*direction));
            push(
                "stop",
                match stop {
                    FindStop::On => "on",
                    FindStop::Before => "before",
                },
            );
        }
        MotionTarget::LineStartNonBlank | MotionTarget::Position(_) => return None,
    }

    Some(())
}

/// A text object type as `object_type` spells it, the inverse of
/// `parse_object_type`.
fn object_type_value(object_type: &TextObjectType, span: Span) -> Value {
    use TextObjectBracket as B;
    use TextObjectQuote as Q;
    let name = match object_type {
        TextObjectType::Word => "word",
        TextObjectType::BigWord => "bigword",
        TextObjectType::Brackets(B::All) => "brackets",
        TextObjectType::Quotes(Q::All) => "quotes",
        TextObjectType::Brackets(B::Parenthesis) => "parentheses",
        TextObjectType::Brackets(B::SquareBracket) => "square_brackets",
        TextObjectType::Brackets(B::CurlyBracket) => "curly_brackets",
        TextObjectType::Brackets(B::AngleBracket) => "angle_brackets",
        TextObjectType::Quotes(Q::SingleQuote) => "single_quotes",
        TextObjectType::Quotes(Q::DoubleQuote) => "double_quotes",
        TextObjectType::Quotes(Q::Tick) => "backticks",
        TextObjectType::Pair { left, right } => {
            return Value::record(
                record! {
                    "left" => Value::string(left.to_string(), span),
                    "right" => Value::string(right.to_string(), span),
                },
                span,
            );
        }
    };
    Value::string(name, span)
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::reedline_config::parse_event;

    /// What [`parse_event`] makes of the value of an event: each edit is its own
    /// entry, so an event with several becomes one event per edit.
    fn as_parsed(event: &ReedlineEvent) -> ReedlineEvent {
        let all = |events: &[ReedlineEvent]| events.iter().map(as_parsed).collect();
        match event {
            ReedlineEvent::Edit(edits) if edits.len() != 1 => ReedlineEvent::Multiple(
                edits
                    .iter()
                    .map(|edit| ReedlineEvent::Edit(vec![edit.clone()]))
                    .collect(),
            ),
            ReedlineEvent::Multiple(events) => ReedlineEvent::Multiple(all(events)),
            ReedlineEvent::UntilFound(events) => ReedlineEvent::UntilFound(all(events)),
            other => other.clone(),
        }
    }

    fn round_trip(event: &ReedlineEvent) -> Option<ReedlineEvent> {
        let config = Config::default();
        let value = event_to_value(event, &config, Span::test_data())?;
        Some(
            parse_event(&value, &config)
                .unwrap_or_else(|error| panic!("{value:?} does not parse: {error}"))
                .unwrap_or_else(|| panic!("{value:?} parses as an unbound key")),
        )
    }

    /// Whatever is written for an event must read back as that event, for every
    /// event reedline binds by default.
    #[test]
    fn default_events_read_back_as_written() {
        let mut tables = KeybindingTables::reedline_defaults();
        for mode in MODES {
            for (key, event) in tables.table_mut(mode).get_keybindings() {
                if let Some(read_back) = round_trip(event) {
                    assert_eq!(read_back, as_parsed(event), "{} {key:?}", mode_name(mode));
                }
            }
        }
    }

    /// The default bindings a config cannot spell, which are shown as reedline
    /// calls them. Adding to this list means a default binding that users see
    /// but cannot write.
    #[test]
    fn default_events_without_a_config_spelling() {
        let mut tables = KeybindingTables::reedline_defaults();
        let mut unspelled: Vec<_> = MODES
            .into_iter()
            .flat_map(|mode| {
                tables
                    .table_mut(mode)
                    .get_keybindings()
                    .values()
                    .filter(|event| round_trip(event).is_none())
                    .map(|event| format!("{event:?}"))
                    .collect::<Vec<_>>()
            })
            .collect();
        unspelled.sort();
        unspelled.dedup();

        assert_eq!(unspelled, Vec::<String>::new());
    }

    #[test]
    fn events_with_fields_read_back_as_written() {
        let text_object = TextObject {
            scope: TextObjectScope::Around,
            object_type: TextObjectType::Pair {
                left: '<',
                right: '>',
            },
            check_next: false,
        };
        let find = MotionTarget::Find {
            ch: 'x',
            direction: Direction::Backward,
            stop: FindStop::Before,
        };
        let edits = [
            EditCommand::MoveToPosition {
                position: 3,
                select: true,
            },
            EditCommand::MoveLeftUntil {
                c: ',',
                select: true,
            },
            EditCommand::InsertString("ls | sort-by size".into()),
            EditCommand::InsertPair {
                open: '(',
                close: ')',
            },
            EditCommand::CutToEndLinewise {
                leave_blank_line: true,
            },
            EditCommand::Change {
                target: find,
                granularity: Granularity::LineWise,
            },
            EditCommand::Extend(MotionTarget::Word {
                kind: WordKind::LongWord,
                edge: WordEdge::End,
                direction: Direction::Forward,
            }),
            EditCommand::PasteAtSelectionEdge {
                direction: Direction::Backward,
                count: 4,
            },
            EditCommand::CutTextObject { text_object },
            EditCommand::ReplaceTextObject {
                old: TextObjectType::Brackets(TextObjectBracket::Parenthesis),
                new: TextObjectType::Quotes(TextObjectQuote::Tick),
            },
        ];
        let events = [
            ReedlineEvent::Menu("history_menu".into()),
            ReedlineEvent::ExecuteHostCommand("clear".into()),
            ReedlineEvent::SwitchMode(PromptEditMode::Helix(PromptHelixMode::Select)),
            ReedlineEvent::UntilFound(vec![
                ReedlineEvent::MenuNext,
                ReedlineEvent::Multiple(vec![ReedlineEvent::Esc, ReedlineEvent::Enter]),
            ]),
        ];

        for event in edits
            .into_iter()
            .map(|edit| ReedlineEvent::Edit(vec![edit]))
            .chain(events)
        {
            assert_eq!(round_trip(&event), Some(event));
        }
    }

    #[test]
    fn events_a_config_cannot_ask_for_have_no_value() {
        for event in [
            ReedlineEvent::Resize(80, 24),
            ReedlineEvent::SwitchMode(PromptEditMode::Custom("mine".into())),
            ReedlineEvent::Edit(vec![EditCommand::ReplaceChars(2, "ab".into())]),
            ReedlineEvent::Edit(vec![EditCommand::Move(MotionTarget::Position(0))]),
        ] {
            assert_eq!(round_trip(&event), None, "{event:?}");
        }
    }

    #[test]
    fn keys_are_named_as_a_keybinding_spells_them() {
        assert_eq!(modifier_name(KeyModifiers::NONE), "none");
        assert_eq!(
            modifier_name(KeyModifiers::SHIFT | KeyModifiers::CONTROL),
            "control_shift"
        );
        assert_eq!(key_code_name(KeyCode::Char('a')), "char_a");
        assert_eq!(key_code_name(KeyCode::Char('A')), "char_u41");
        assert_eq!(key_code_name(KeyCode::Char(' ')), "space");
        assert_eq!(key_code_name(KeyCode::F(5)), "f5");
    }

    /// The rows of `mode` for one key.
    fn rows_for(rows: &[Value], mode: &str, modifier: &str, keycode: &str) -> Vec<Record> {
        rows.iter()
            .map(|row| row.as_record().expect("a row is a record").clone())
            .filter(|row| {
                [("mode", mode), ("modifier", modifier), ("keycode", keycode)]
                    .into_iter()
                    .all(|(column, expected)| {
                        row.get(column).and_then(|value| value.as_str().ok()) == Some(expected)
                    })
            })
            .collect()
    }

    fn keybinding(name: &str, modifier: &str, keycode: &str, event: Value) -> ParsedKeybinding {
        ParsedKeybinding {
            name: Some(Value::test_string(name)),
            modifier: Value::test_string(modifier),
            keycode: Value::test_string(keycode),
            event,
            mode: Value::test_string("emacs"),
        }
    }

    #[test]
    fn each_binding_says_where_it_comes_from() {
        let mut config = Config::default();
        let submit = Value::test_record(record! { "send" => Value::test_string("submit") });
        config
            .keybindings
            .push(keybinding("mine", "control", "char_l", submit.clone()));
        config.keybindings.push(keybinding(
            "gone",
            "control",
            "char_c",
            Value::test_nothing(),
        ));
        let rows = active_keybindings(&config, Span::test_data()).unwrap();
        let column = |row: &Record, name: &str| row.get(name).cloned().unwrap();

        // A config entry over a binding of reedline's.
        let [mine] = &rows_for(&rows, "emacs", "control", "char_l")[..] else {
            panic!("ctrl-l is bound once in emacs mode");
        };
        assert_eq!(column(mine, "source"), Value::test_string("config"));
        assert_eq!(column(mine, "name"), Value::test_string("mine"));
        assert_eq!(column(mine, "event"), submit);
        let shadowed = column(mine, "shadows").into_record().unwrap();
        assert_eq!(column(&shadowed, "source"), Value::test_string("reedline"));
        assert_eq!(
            column(&shadowed, "event"),
            Value::test_record(record! { "send" => Value::test_string("clearscreen") })
        );

        // One of the entries Nushell ships.
        let [help] = &rows_for(&rows, "emacs", "none", "f1")[..] else {
            panic!("f1 is bound once in emacs mode");
        };
        assert_eq!(column(help, "source"), Value::test_string("nushell"));
        assert_eq!(column(help, "shadows"), Value::test_nothing());

        // An untouched binding of reedline's, and a key the config unbinds.
        let [enter] = &rows_for(&rows, "emacs", "none", "enter")[..] else {
            panic!("enter is bound once in emacs mode");
        };
        assert_eq!(column(enter, "source"), Value::test_string("reedline"));
        assert!(rows_for(&rows, "emacs", "control", "char_c").is_empty());
        assert_eq!(rows_for(&rows, "vi_insert", "control", "char_c").len(), 1);
    }
}
