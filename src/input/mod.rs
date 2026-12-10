#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dispatch {
    Quit,
    Close,
    Ignored,
    Blocked,
}

pub fn dispatch_global(
    command: GlobalCommand,
    modal_open: bool,
    text_input_focused: bool,
) -> Dispatch {
    match command {
        GlobalCommand::Quit => {
            if modal_open || text_input_focused {
                Dispatch::Blocked
            } else {
                Dispatch::Quit
            }
        }
        GlobalCommand::Escape => {
            if modal_open {
                Dispatch::Close
            } else {
                Dispatch::Ignored
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlobalCommand {
    Quit,
    Escape,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quit_is_blocked_while_text_or_a_modal_owns_focus() {
        assert_eq!(
            dispatch_global(GlobalCommand::Quit, false, true),
            Dispatch::Blocked
        );
        assert_eq!(
            dispatch_global(GlobalCommand::Quit, true, false),
            Dispatch::Blocked
        );
        assert_eq!(
            dispatch_global(GlobalCommand::Quit, false, false),
            Dispatch::Quit
        );
        assert_eq!(
            dispatch_global(GlobalCommand::Escape, true, false),
            Dispatch::Close
        );
        assert_eq!(
            dispatch_global(GlobalCommand::Escape, false, false),
            Dispatch::Ignored
        );
    }
}
