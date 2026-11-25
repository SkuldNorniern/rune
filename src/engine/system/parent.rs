//! The Aurea window as the parent Wry builds child views into.

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use std::num::NonZeroIsize;

    use aurea::Window;
    use wry::raw_window_handle::{
        HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle,
    };

    /// Borrows the window's `HWND`; Aurea's own handle impl needs its `wgpu` feature.
    pub struct Parent<'a>(pub &'a Window);

    impl HasWindowHandle for Parent<'_> {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            let hwnd = NonZeroIsize::new(self.0.handle() as isize).ok_or(HandleError::Unavailable)?;
            let raw = RawWindowHandle::Win32(Win32WindowHandle::new(hwnd));
            // SAFETY: the HWND belongs to the borrowed window, which outlives the handle.
            Ok(unsafe { WindowHandle::borrow_raw(raw) })
        }
    }
}

#[cfg(not(windows))]
mod imp {
    /// Aurea's window implements the handle traits itself here.
    pub struct Parent<'a>(pub &'a aurea::Window);

    impl wry::raw_window_handle::HasWindowHandle for Parent<'_> {
        fn window_handle(
            &self,
        ) -> Result<wry::raw_window_handle::WindowHandle<'_>, wry::raw_window_handle::HandleError>
        {
            self.0.window_handle()
        }
    }
}

pub use imp::Parent;
