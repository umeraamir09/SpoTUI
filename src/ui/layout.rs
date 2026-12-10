pub const MIN_TERMINAL_WIDTH: u16 = 52;
pub const MIN_TERMINAL_HEIGHT: u16 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutMode {
    Large,
    Medium,
    Compact,
    TooSmall,
}

pub fn resolve_layout_mode(width: u16, height: u16) -> LayoutMode {
    if width < MIN_TERMINAL_WIDTH || height < MIN_TERMINAL_HEIGHT {
        LayoutMode::TooSmall
    } else if width < 76 || height < 24 {
        LayoutMode::Compact
    } else if width >= 110 && height >= 30 {
        LayoutMode::Large
    } else {
        LayoutMode::Medium
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_the_existing_breakpoints() {
        assert_eq!(resolve_layout_mode(140, 40), LayoutMode::Large);
        assert_eq!(resolve_layout_mode(110, 30), LayoutMode::Large);
        assert_eq!(resolve_layout_mode(109, 30), LayoutMode::Medium);
        assert_eq!(resolve_layout_mode(90, 26), LayoutMode::Medium);
        assert_eq!(resolve_layout_mode(76, 24), LayoutMode::Medium);
        assert_eq!(resolve_layout_mode(75, 24), LayoutMode::Compact);
        assert_eq!(resolve_layout_mode(72, 22), LayoutMode::Compact);
        assert_eq!(resolve_layout_mode(52, 16), LayoutMode::Compact);
        assert_eq!(resolve_layout_mode(51, 16), LayoutMode::TooSmall);
        assert_eq!(resolve_layout_mode(52, 15), LayoutMode::TooSmall);
        assert_eq!(MIN_TERMINAL_WIDTH, 52);
        assert_eq!(MIN_TERMINAL_HEIGHT, 16);
    }
}
