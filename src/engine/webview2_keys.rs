//! Browser shortcuts while a WebView2 page has keyboard focus.
//!
//! WebView2 handles input in its own browser process, so keys typed into a
//! page never reach the Aurea window. WebView2 reports the ones that could
//! be shortcuts through `AcceleratorKeyPressed`; this keeps the browser's
//! own shortcuts from the page and hands them to the window instead.
//!
//! The only unsafe code in Rune: the WebView2 COM calls.
#![allow(unsafe_code)]

use webview2_com::AcceleratorKeyPressedEventHandler;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_KEY_EVENT_KIND, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN,
    COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VIRTUAL_KEY, VK_CONTROL, VK_F5, VK_LEFT, VK_MENU, VK_RIGHT, VK_SHIFT, VK_TAB,
};
use wry::{WebView, WebViewExtWindows};

use super::{EngineEvent, EventSink};
use crate::browser::TabId;
use crate::browser::shortcuts::{self, Key, Mods};

/// Starts forwarding `webview`'s shortcuts as [`EngineEvent::Shortcut`].
pub fn forward(webview: &WebView, tab: TabId, sink: EventSink) -> windows::core::Result<()> {
    let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_controller, args| {
        let Some(args) = args else {
            return Ok(());
        };
        let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
        let mut virtual_key = 0u32;
        // SAFETY: `args` is a live COM object for the duration of the
        // callback, and both out-pointers point at locals.
        unsafe {
            args.KeyEventKind(&mut kind)?;
            args.VirtualKey(&mut virtual_key)?;
        }
        if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
            && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
        {
            return Ok(());
        }
        let Some(key) = key(virtual_key) else {
            return Ok(());
        };
        let Some(shortcut) = shortcuts::shortcut(key, held()) else {
            return Ok(());
        };
        // SAFETY: as above.
        unsafe { args.SetHandled(true)? };
        sink.post(EngineEvent::Shortcut { tab, shortcut });
        Ok(())
    }));
    let mut token = 0i64;
    // SAFETY: the controller belongs to `webview`, which is alive, and the
    // handler is a valid COM object that the controller now holds a reference to.
    unsafe {
        webview
            .controller()
            .add_AcceleratorKeyPressed(&handler, &mut token)
    }
}

fn key(virtual_key: u32) -> Option<Key> {
    let vk = VIRTUAL_KEY(u16::try_from(virtual_key).ok()?);
    Some(match vk {
        VK_TAB => Key::Tab,
        VK_F5 => Key::F5,
        VK_LEFT => Key::Left,
        VK_RIGHT => Key::Right,
        _ => match char::from_u32(virtual_key)? {
            'T' => Key::T,
            'W' => Key::W,
            'L' => Key::L,
            'R' => Key::R,
            _ => return None,
        },
    })
}

fn held() -> Mods {
    // SAFETY: GetKeyState only reads this thread's keyboard state.
    let down = |vk: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(vk.0)) } < 0;
    Mods {
        ctrl: down(VK_CONTROL),
        shift: down(VK_SHIFT),
        alt: down(VK_MENU),
    }
}
