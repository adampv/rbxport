//! Keeps the page clear of what iPadOS draws over an app: the clock and the battery, the bar at the bottom, and the
//! buttons of a window. The page itself then needs no rules for them.
#![allow(unsafe_code, reason = "Apple's UIKit")]
use objc2::{runtime::NSObjectProtocol, sel, MainThreadOnly};
use objc2_foundation::NSArray;
use objc2_ui_kit::{NSLayoutConstraint, UIView, UIViewLayoutRegion, UIViewLayoutRegionAdaptivityAxis};
use tauri::{AppHandle, Manager};

pub fn keep_clear(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else { return };
    let asked = window.with_webview(|webview| {
        // SAFETY: on an iPad this is the web view, which is a `UIView`. It is alive, and Tauri calls this on the main thread.
        let page = unsafe { webview.inner().cast::<UIView>().as_ref() };
        let Some((page, around)) = page.and_then(|page| Some((page, page.superview()?))) else { return };
        // Only iPadOS 26 has windows with buttons in the corner, and this way to stay below them.
        let free = if around.respondsToSelector(sel!(layoutGuideForLayoutRegion:)) {
            let below = UIViewLayoutRegionAdaptivityAxis::Vertical;
            around.layoutGuideForLayoutRegion(&UIViewLayoutRegion::safeAreaLayoutRegionWithCornerAdaptation(below))
        } else {
            around.safeAreaLayoutGuide()
        };
        page.setTranslatesAutoresizingMaskIntoConstraints(false);
        let edges = [
            page.topAnchor().constraintEqualToAnchor(&free.topAnchor()),
            page.bottomAnchor().constraintEqualToAnchor(&free.bottomAnchor()),
            page.leftAnchor().constraintEqualToAnchor(&free.leftAnchor()),
            page.rightAnchor().constraintEqualToAnchor(&free.rightAnchor()),
        ];
        NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&edges), page.mtm());
    });
    if let Err(error) = asked { tracing::warn!(%error, "the page may lie under the clock"); }
}
