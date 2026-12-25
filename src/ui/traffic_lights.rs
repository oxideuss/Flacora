//! macOS: the traffic lights sit centred in the top bar, as far from the window's left edge as
//! from the bar's top. AppKit puts them in a 28 pt title bar; the top bar is taller.
//!
//! AppKit moves them back after a resize or a style change, so the top bar places them on every
//! frame (a no-op when they are in place). Full screen gives them back to AppKit, which shows them
//! in its own title bar at the top of the screen: entering restores AppKit's positions, and
//! leaving hides the title bar until the transition ends, since AppKit lays it out again during
//! the transition. Other platforms do nothing.

/// Places the traffic lights of the app's windows in a top bar `bar` points high.
pub fn place(bar: f32) {
    #[cfg(target_os = "macos")]
    if !crate::headless() {
        imp::place(f64::from(bar));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = bar;
}

#[cfg(target_os = "macos")]
mod imp {
    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, Bool};
    use objc2::{Encode, Encoding, class, msg_send};
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    /// `NSWindowStyleMaskTitled`.
    const TITLED: usize = 1 << 0;
    /// `NSWindowStyleMaskFullScreen`, set from the start of the enter transition.
    const FULL_SCREEN: usize = 1 << 14;
    /// `NSWindowButton`: close, minimize, zoom.
    const BUTTONS: [usize; 3] = [0, 1, 2];

    #[repr(C)]
    #[derive(Clone, Copy, PartialEq)]
    struct CGPoint {
        x: f64,
        y: f64,
    }

    // SAFETY: matches CoreGraphics' 64-bit `CGPoint`: two `double`s, `#[repr(C)]`, same order.
    unsafe impl Encode for CGPoint {
        const ENCODING: Encoding = Encoding::Struct("CGPoint", &[Encoding::Double, Encoding::Double]);
    }

    #[repr(C)]
    #[derive(Clone, Copy, PartialEq)]
    struct CGSize {
        w: f64,
        h: f64,
    }

    // SAFETY: matches CoreGraphics' 64-bit `CGSize`: two `double`s, `#[repr(C)]`, same order.
    unsafe impl Encode for CGSize {
        const ENCODING: Encoding = Encoding::Struct("CGSize", &[Encoding::Double, Encoding::Double]);
    }

    #[repr(C)]
    #[derive(Clone, Copy, PartialEq)]
    struct CGRect {
        origin: CGPoint,
        size: CGSize,
    }

    // SAFETY: matches CoreGraphics' 64-bit `CGRect`: a `CGPoint` then a `CGSize`, `#[repr(C)]`.
    unsafe impl Encode for CGRect {
        const ENCODING: Encoding = Encoding::Struct("CGRect", &[CGPoint::ENCODING, CGSize::ENCODING]);
    }

    /// One window's traffic lights.
    struct Lights {
        window: Retained<AnyObject>,
        /// The top bar's height, in points.
        bar: Cell<f64>,
        /// AppKit's own title bar frame and button origins, from before the first move.
        native: Cell<Option<(CGRect, [CGPoint; 3])>>,
        /// Full screen, or a transition into or out of it, is under way: AppKit owns the buttons.
        held: Cell<bool>,
    }

    /// A window's lights and the full screen observers that keep them.
    struct Watched {
        lights: Rc<Lights>,
        _tokens: Vec<Retained<AnyObject>>,
    }

    thread_local! {
        static WINDOWS: RefCell<Vec<Watched>> = const { RefCell::new(Vec::new()) };
    }

    pub fn place(bar: f64) {
        // SAFETY: called on the main thread while building a frame; `sharedApplication` and
        // `windows` are public AppKit methods, and each window is null-checked before use.
        unsafe {
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let Some(app) = app.as_ref() else { return };
            let windows: *mut AnyObject = msg_send![app, windows];
            let Some(windows) = windows.as_ref() else { return };
            let count: usize = msg_send![windows, count];
            for i in 0..count {
                let window: *mut AnyObject = msg_send![windows, objectAtIndex: i];
                let Some(window) = window.as_ref() else { continue };
                let style: usize = msg_send![window, styleMask];
                if style & TITLED == 0 || buttons(window).is_none() {
                    continue;
                }
                let Some(lights) = watch(window) else { continue };
                lights.bar.set(bar);
                if style & FULL_SCREEN == 0 && !lights.held.get() {
                    lights.place();
                }
            }
        }
    }

    /// The lights of `window`, watching its full screen transitions from the first call.
    ///
    /// # Safety
    /// `window` is a live `NSWindow`, used on the main thread.
    unsafe fn watch(window: &AnyObject) -> Option<Rc<Lights>> {
        let known = WINDOWS.with_borrow(|all| {
            all.iter().find(|w| std::ptr::eq(&*w.lights.window, window)).map(|w| Rc::clone(&w.lights))
        });
        if known.is_some() {
            return known;
        }
        // SAFETY: `window` is live (see above); `retain` adds a reference that `Retained` gives
        // back when dropped.
        let retained = unsafe { Retained::retain(std::ptr::from_ref(window).cast_mut())? };
        let lights = Rc::new(Lights {
            window: retained,
            bar: Cell::new(0.0),
            native: Cell::new(None),
            held: Cell::new(false),
        });
        let mut tokens = Vec::new();
        for (name, step) in [
            (c"NSWindowWillEnterFullScreenNotification", Step::WillEnter),
            (c"NSWindowWillExitFullScreenNotification", Step::WillExit),
            (c"NSWindowDidExitFullScreenNotification", Step::DidExit),
        ] {
            let observed = Rc::clone(&lights);
            let block = RcBlock::new(move |_note: *mut AnyObject| observed.transition(step));
            // SAFETY: `stringWithUTF8String:` copies a valid C string. The observer only gets
            // this window's notifications; with no queue, the block runs synchronously on the
            // posting (main) thread. The centre copies the block; the token is kept for the
            // window's lifetime, which is the app's.
            let token: Option<Retained<AnyObject>> = unsafe {
                let name: *mut AnyObject = msg_send![class!(NSString), stringWithUTF8String: name.as_ptr()];
                let Some(name) = name.as_ref() else { continue };
                let center: *mut AnyObject = msg_send![class!(NSNotificationCenter), defaultCenter];
                let queue: *mut AnyObject = std::ptr::null_mut();
                msg_send![
                    center,
                    addObserverForName: name,
                    object: window,
                    queue: queue,
                    usingBlock: &*block
                ]
            };
            tokens.extend(token);
        }
        WINDOWS.with_borrow_mut(|all| all.push(Watched { lights: Rc::clone(&lights), _tokens: tokens }));
        Some(lights)
    }

    #[derive(Clone, Copy)]
    enum Step {
        WillEnter,
        WillExit,
        DidExit,
    }

    impl Lights {
        fn transition(&self, step: Step) {
            match step {
                Step::WillEnter => {
                    self.held.set(true);
                    self.set_hidden(false);
                    self.restore();
                }
                Step::WillExit => {
                    self.held.set(true);
                    self.set_hidden(true);
                }
                Step::DidExit => {
                    self.held.set(false);
                    self.place();
                    self.set_hidden(false);
                }
            }
        }

        /// Moves the buttons into the top bar, centred, with AppKit's spacing between them.
        fn place(&self) {
            let window = &*self.window;
            // SAFETY: `window` is the live `NSWindow` this holds, used on the main thread; only
            // public `NSWindow` and `NSView` methods, on null-checked objects.
            unsafe {
                let Some([close, minimize, zoom]) = buttons(window) else { return };
                let Some(container) = titlebar_container(close) else { return };
                let frame_of = |view: &AnyObject| -> CGRect { msg_send![view, frame] };
                if self.native.get().is_none() {
                    let origins = [close, minimize, zoom].map(|b| frame_of(b).origin);
                    self.native.set(Some((frame_of(container), origins)));
                }
                // Views put the origin bottom left: the container's bottom goes `bar` below the
                // window's top, so the buttons centre in the bar.
                let bar = self.bar.get();
                let window_frame: CGRect = msg_send![window, frame];
                let mut frame = frame_of(container);
                frame.size.h = bar;
                frame.origin.y = window_frame.size.h - bar;
                if frame_of(container) != frame {
                    let _: () = msg_send![container, setFrame: frame];
                }
                let native = self.native.get().map(|(_, origins)| origins);
                let spacing = native.map_or(20.0, |o| o[1].x - o[0].x);
                let size = frame_of(close).size;
                let top = ((bar - size.h) / 2.0).round();
                for (i, button) in [close, minimize, zoom].into_iter().enumerate() {
                    let origin = CGPoint { x: top + i as f64 * spacing, y: top };
                    if frame_of(button).origin != origin {
                        let _: () = msg_send![button, setFrameOrigin: origin];
                    }
                }
            }
        }

        /// Puts the title bar and buttons back where AppKit had them; nothing before a move.
        fn restore(&self) {
            let Some((frame, origins)) = self.native.get() else { return };
            // SAFETY: as in `place`.
            unsafe {
                let Some(buttons) = buttons(&self.window) else { return };
                if let Some(container) = titlebar_container(buttons[0]) {
                    let _: () = msg_send![container, setFrame: frame];
                }
                for (button, origin) in buttons.into_iter().zip(origins) {
                    let _: () = msg_send![button, setFrameOrigin: origin];
                }
            }
        }

        /// Hides or shows the title bar with its buttons.
        fn set_hidden(&self, hidden: bool) {
            // SAFETY: as in `place`; `setHidden:` is a public `NSView` method.
            unsafe {
                if let Some(container) = buttons(&self.window).and_then(|b| titlebar_container(b[0])) {
                    let _: () = msg_send![container, setHidden: Bool::new(hidden)];
                }
            }
        }
    }

    /// The window's close, minimize and zoom buttons, if it has all three.
    ///
    /// # Safety
    /// `window` is a live `NSWindow`, used on the main thread.
    unsafe fn buttons(window: &AnyObject) -> Option<[&AnyObject; 3]> {
        let [a, b, c] = BUTTONS.map(|kind| {
            // SAFETY: a public `NSWindow` method; null when the window has no such button.
            let button: *mut AnyObject = unsafe { msg_send![window, standardWindowButton: kind] };
            // SAFETY: non-null, it is a button the window keeps alive.
            unsafe { button.as_ref() }
        });
        Some([a?, b?, c?])
    }

    /// The title bar view holding `button`: the nearest ancestor whose class name ends in
    /// `TitlebarContainerView`.
    ///
    /// # Safety
    /// `button` is a live `NSView`, used on the main thread.
    unsafe fn titlebar_container(button: &AnyObject) -> Option<&AnyObject> {
        let mut current = button;
        for _ in 0..4 {
            // SAFETY: `current` is a live view; `superview` may be null.
            let parent: *mut AnyObject = unsafe { msg_send![current, superview] };
            // SAFETY: a non-null superview is a live view; the hierarchy doesn't change here.
            current = unsafe { parent.as_ref()? };
            if current.class().name().to_bytes().ends_with(b"TitlebarContainerView") {
                return Some(current);
            }
        }
        None
    }
}
