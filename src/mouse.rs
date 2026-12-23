//! Eventos do mouse → sequências VT, para programas como nvim, lazygit e tmux.

use alacritty_terminal::term::TermMode;
use winit::event::MouseButton;
use winit::keyboard::ModifiersState;

pub const WHEEL_UP: u8 = 64;
pub const WHEEL_DOWN: u8 = 65;
/// Movimento sem nenhum botão apertado.
pub const NO_BUTTON: u8 = 3;

#[derive(Clone, Copy, PartialEq)]
pub enum Action {
    Press,
    Release,
    Move,
}

pub fn button_code(button: MouseButton) -> Option<u8> {
    match button {
        MouseButton::Left => Some(0),
        MouseButton::Middle => Some(1),
        MouseButton::Right => Some(2),
        _ => None,
    }
}

/// Bytes de um evento na célula (linha, coluna), contadas de zero. `None` se o
/// programa não pediu esse evento ou se o formato antigo não alcança a célula.
pub fn report(
    mode: TermMode,
    code: u8,
    action: Action,
    (row, col): (usize, usize),
    mods: ModifiersState,
) -> Option<Vec<u8>> {
    let wanted = match action {
        Action::Move if code == NO_BUTTON => mode.contains(TermMode::MOUSE_MOTION),
        Action::Move => mode.intersects(TermMode::MOUSE_MOTION | TermMode::MOUSE_DRAG),
        _ => mode.intersects(TermMode::MOUSE_MODE),
    };
    if !wanted {
        return None;
    }
    let extra = 4 * mods.shift_key() as u8
        + 8 * mods.alt_key() as u8
        + 16 * mods.control_key() as u8
        + 32 * (action == Action::Move) as u8;
    let (x, y) = (col + 1, row + 1);
    if mode.contains(TermMode::SGR_MOUSE) {
        let end = if action == Action::Release { 'm' } else { 'M' };
        return Some(format!("\x1b[<{};{x};{y}{end}", code + extra).into_bytes());
    }
    // Formato antigo: um byte por coordenada, sem dizer qual botão foi solto.
    if x > 223 || y > 223 {
        return None;
    }
    let code = if action == Action::Release {
        NO_BUTTON
    } else {
        code
    };
    Some(vec![
        0x1b,
        b'[',
        b'M',
        32 + code + extra,
        32 + x as u8,
        32 + y as u8,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: ModifiersState = ModifiersState::empty();

    #[test]
    fn sgr_reports() {
        let mode = TermMode::MOUSE_REPORT_CLICK | TermMode::SGR_MOUSE;
        assert_eq!(
            report(mode, 0, Action::Press, (4, 9), NONE).unwrap(),
            b"\x1b[<0;10;5M"
        );
        assert_eq!(
            report(mode, 0, Action::Release, (4, 9), NONE).unwrap(),
            b"\x1b[<0;10;5m"
        );
        assert_eq!(
            report(
                mode,
                WHEEL_DOWN,
                Action::Press,
                (0, 0),
                ModifiersState::CONTROL
            )
            .unwrap(),
            b"\x1b[<81;1;1M"
        );
    }

    #[test]
    fn motion_only_when_asked() {
        let click = TermMode::MOUSE_REPORT_CLICK | TermMode::SGR_MOUSE;
        let drag = TermMode::MOUSE_DRAG | TermMode::SGR_MOUSE;
        assert_eq!(report(click, 0, Action::Move, (0, 0), NONE), None);
        assert_eq!(report(drag, NO_BUTTON, Action::Move, (0, 0), NONE), None);
        assert_eq!(
            report(drag, 0, Action::Move, (0, 0), NONE).unwrap(),
            b"\x1b[<32;1;1M"
        );
        assert_eq!(report(TermMode::NONE, 0, Action::Press, (0, 0), NONE), None);
    }

    #[test]
    fn legacy_format_has_a_limit() {
        let mode = TermMode::MOUSE_REPORT_CLICK;
        assert_eq!(
            report(mode, 2, Action::Release, (1, 1), NONE).unwrap(),
            [0x1b, b'[', b'M', 35, 34, 34]
        );
        assert_eq!(report(mode, 0, Action::Press, (0, 300), NONE), None);
    }
}
