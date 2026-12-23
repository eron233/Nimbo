//! Conversions between window events and engine input.
use servo::{Code, Key, KeyState, KeyboardEvent, Location, Modifiers, MouseButton, NamedKey};
use winit::event::{ElementState, KeyEvent};
use winit::keyboard::{self as wk, KeyLocation, ModifiersState, PhysicalKey};
use winit::window::CursorIcon;

pub fn modifiers(state: ModifiersState) -> Modifiers {
    let mut out = Modifiers::empty();
    for (held, flag) in [
        (state.control_key(), Modifiers::CONTROL),
        (state.shift_key(), Modifiers::SHIFT),
        (state.alt_key(), Modifiers::ALT),
        (state.super_key(), Modifiers::META),
    ] {
        out.set(flag, held);
    }
    out
}

pub fn keyboard(event: &KeyEvent, state: ModifiersState) -> KeyboardEvent {
    let location = match event.location {
        KeyLocation::Standard => Location::Standard,
        KeyLocation::Left => Location::Left,
        KeyLocation::Right => Location::Right,
        KeyLocation::Numpad => Location::Numpad,
    };
    let pressed = match event.state {
        ElementState::Pressed => KeyState::Down,
        ElementState::Released => KeyState::Up,
    };
    KeyboardEvent::new_without_event(pressed, key(&event.logical_key), code(event.physical_key), location, modifiers(state), event.repeat, false)
}

/// Both libraries name keys after the W3C UI Events specification, except where noted.
fn key(key: &wk::Key) -> Key {
    match key {
        wk::Key::Character(text) => Key::Character(text.to_string()),
        wk::Key::Named(wk::NamedKey::Space) => Key::Character(" ".into()),
        wk::Key::Named(wk::NamedKey::Super) => Key::Named(NamedKey::Meta),
        wk::Key::Named(named) => format!("{named:?}").parse().map_or(Key::Named(NamedKey::Unidentified), Key::Named),
        wk::Key::Dead(_) => Key::Named(NamedKey::Dead),
        wk::Key::Unidentified(_) => Key::Named(NamedKey::Unidentified),
    }
}

fn code(key: PhysicalKey) -> Code {
    match key {
        PhysicalKey::Code(wk::KeyCode::SuperLeft) => Code::MetaLeft,
        PhysicalKey::Code(wk::KeyCode::SuperRight) => Code::MetaRight,
        PhysicalKey::Code(code) => format!("{code:?}").parse().unwrap_or(Code::Unidentified),
        PhysicalKey::Unidentified(_) => Code::Unidentified,
    }
}

pub fn button(button: winit::event::MouseButton) -> MouseButton {
    match button {
        winit::event::MouseButton::Left => MouseButton::Primary,
        winit::event::MouseButton::Right => MouseButton::Secondary,
        winit::event::MouseButton::Middle => MouseButton::Auxiliary,
        winit::event::MouseButton::Back => MouseButton::Back,
        winit::event::MouseButton::Forward => MouseButton::Forward,
        winit::event::MouseButton::Other(n) => MouseButton::Other(n),
    }
}

/// `None` hides the pointer.
pub fn cursor(cursor: servo::Cursor) -> Option<CursorIcon> {
    use servo::Cursor::*;
    Some(match cursor {
        None => return Option::None,
        Default => CursorIcon::Default,
        Pointer => CursorIcon::Pointer,
        ContextMenu => CursorIcon::ContextMenu,
        Help => CursorIcon::Help,
        Progress => CursorIcon::Progress,
        Wait => CursorIcon::Wait,
        Cell => CursorIcon::Cell,
        Crosshair => CursorIcon::Crosshair,
        Text => CursorIcon::Text,
        VerticalText => CursorIcon::VerticalText,
        Alias => CursorIcon::Alias,
        Copy => CursorIcon::Copy,
        Move => CursorIcon::Move,
        NoDrop => CursorIcon::NoDrop,
        NotAllowed => CursorIcon::NotAllowed,
        Grab => CursorIcon::Grab,
        Grabbing => CursorIcon::Grabbing,
        EResize => CursorIcon::EResize,
        NResize => CursorIcon::NResize,
        NeResize => CursorIcon::NeResize,
        NwResize => CursorIcon::NwResize,
        SResize => CursorIcon::SResize,
        SeResize => CursorIcon::SeResize,
        SwResize => CursorIcon::SwResize,
        WResize => CursorIcon::WResize,
        EwResize => CursorIcon::EwResize,
        NsResize => CursorIcon::NsResize,
        NeswResize => CursorIcon::NeswResize,
        NwseResize => CursorIcon::NwseResize,
        ColResize => CursorIcon::ColResize,
        RowResize => CursorIcon::RowResize,
        AllScroll => CursorIcon::AllScroll,
        ZoomIn => CursorIcon::ZoomIn,
        ZoomOut => CursorIcon::ZoomOut,
    })
}
