//! Apple's dialogs for files, and what iPadOS says about a chosen place. The rules are in `places.rs`, which is tested on
//! any computer. This file only asks.
#![allow(unsafe_code, reason = "calls Apple's Objective-C interfaces")]
#![allow(clippy::cast_precision_loss, reason = "sizes for a person to read")]
use std::cell::{Cell, RefCell};
use std::ffi::CStr;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::time::Duration;

use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly, Message};
use objc2_foundation::{
    NSArray, NSData, NSString, NSURLBookmarkCreationOptions, NSURLBookmarkResolutionOptions, NSURLLocalizedNameKey, NSURLResourceKey,
    NSURLVolumeIsEjectableKey, NSURLVolumeIsInternalKey, NSURLVolumeIsLocalKey, NSURLVolumeIsReadOnlyKey, NSURLVolumeLocalizedFormatDescriptionKey,
    NSURLVolumeLocalizedNameKey, NSURLVolumeMaximumFileSizeKey, NSURLVolumeNameKey, NSURLVolumeSubtypeKey, NSURLVolumeTypeNameKey, NSURL,
};
use objc2_ui_kit::{UIDocumentPickerDelegate, UIDocumentPickerViewController, UIModalPresentationStyle, UIViewController};
use objc2_uniform_type_identifiers::{UTType, UTTypeFolder, UTTypeItem};
use tauri::WebviewWindow;

use super::places::{plain, Drive, Pick, System};

/// The permission to use a place outside the app's folder. It ends when this is dropped.
pub struct Scope(Retained<NSURL>);

impl Scope {
    /// `None` when iPadOS gives none. For a place that needs no permission it says so, too.
    fn begin(url: &Retained<NSURL>) -> Option<Self> {
        // SAFETY: ended once, in `drop`.
        unsafe { url.startAccessingSecurityScopedResource() }.then(|| Self(url.clone()))
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        // SAFETY: there is a `Scope` only after a start that worked.
        unsafe { self.0.stopAccessingSecurityScopedResource() }
    }
}

pub struct Apple {
    /// The app's own folder.
    pub home: PathBuf,
}

impl System for Apple {
    type Access = Option<Scope>;

    fn find(&self, bookmark: &[u8]) -> Option<Pick<Self::Access>> {
        // The thread that asks for a missing stick runs as long as the app, and Apple's leftovers would pile up on it.
        autoreleasepool(|_| {
            let data = NSData::with_bytes(bookmark);
            // Apple describes two ways to get the permission back. The second is for the case that the first gives none.
            let quiet = NSURLBookmarkResolutionOptions::WithoutUI;
            [quiet | NSURLBookmarkResolutionOptions::WithoutImplicitStartAccessing, quiet].into_iter().find_map(|options| {
                let mut stale = Bool::NO;
                // SAFETY: `stale` outlives the call.
                let url = unsafe { NSURL::URLByResolvingBookmarkData_options_relativeToURL_bookmarkDataIsStale_error(&data, options, None, &raw mut stale) }.ok()?;
                let mut pick = pick(&url).filter(|pick| self.opens(&pick.path))?;
                if !stale.as_bool() { pick.bookmark = None; }
                Some(pick)
            })
        })
    }

    fn opens(&self, folder: &Path) -> bool { std::fs::read_dir(folder).is_ok() }

    fn drive(&self, folder: &Path) -> Option<Drive> { drive(folder, &self.home) }
}

/// A place that the person picked, with everything needed to use it now and to find it again.
pub fn pick(url: &Retained<NSURL>) -> Option<Pick<Option<Scope>>> {
    let path = url.to_file_path()?;
    let access = Scope::begin(url);
    // Only works while the permission lasts.
    let bookmark = url.bookmarkDataWithOptions_includingResourceValuesForKeys_relativeToURL_error(NSURLBookmarkCreationOptions(0), None, None);
    let bookmark = bookmark.inspect_err(|error| tracing::warn!(%error, "iPadOS gives no bookmark for a chosen place")).ok();
    Some(Pick { name: name(url, &path), bookmark: bookmark.map(|data| data.to_vec()), path, access })
}

/// What Files calls it. The folder's own name on the way to a stick is only a long number.
fn name(url: &NSURL, path: &Path) -> Option<String> {
    let number = path.file_name().unwrap_or_default().to_string_lossy();
    // SAFETY: names that Foundation defines.
    let keys = unsafe { [NSURLLocalizedNameKey, NSURLVolumeLocalizedNameKey, NSURLVolumeNameKey] };
    let on_drive = path.parent().and_then(Path::file_name).is_some_and(|service| service == super::places::SERVICE);
    let keys = if on_drive { [keys[1], keys[2], keys[0]] } else { [keys[0]; 3] };
    keys.into_iter().filter_map(|key| text(url, key)).find(|name| !name.is_empty() && (!on_drive || *name != number))
}

fn text(url: &NSURL, key: &NSURLResourceKey) -> Option<String> { value(url, key)?.downcast::<NSString>().ok().map(|text| text.to_string()) }

fn value(url: &NSURL, key: &NSURLResourceKey) -> Option<Retained<AnyObject>> {
    let mut value: Option<Retained<AnyObject>> = None;
    // SAFETY: `value` outlives the call.
    unsafe { url.getResourceValue_forKey_error(&mut value, key) }.ok()?;
    value
}

/// All that iPadOS says about the drive of a folder, for a report. It holds no name.
pub fn describe(folder: &Path) -> Vec<String> {
    let mut lines = vec![match rustix::fs::statfs(folder) {
        Err(error) => format!("the system says nothing about the drive: {error}"),
        Ok(facts) => format!(
            "the system calls its format \"{}\", type {}, flags {:#x}, {:.1} GB, pieces of {} bytes, starts at {}",
            word(&facts.f_fstypename), facts.f_fssubtype, facts.f_flags, facts.f_blocks as f64 * f64::from(facts.f_bsize) / 1e9, facts.f_bsize,
            if plain(Path::new(&word(&facts.f_mntonname))) == plain(folder) { "the chosen folder" } else { "another folder" },
        ),
    }];
    let Some(url) = NSURL::from_directory_path(folder) else { return lines };
    // SAFETY: names that Foundation defines.
    let keys = unsafe {
        [("format", NSURLVolumeLocalizedFormatDescriptionKey), ("type", NSURLVolumeTypeNameKey), ("subtype", NSURLVolumeSubtypeKey),
            ("largest file", NSURLVolumeMaximumFileSizeKey), ("local", NSURLVolumeIsLocalKey), ("internal", NSURLVolumeIsInternalKey),
            ("ejectable", NSURLVolumeIsEjectableKey), ("read only", NSURLVolumeIsReadOnlyKey)]
    };
    let said = keys.map(|(name, key)| {
        // SAFETY: every object has a description, and it is a text.
        let said = value(&url, key).map(|value| -> Retained<NSString> { unsafe { msg_send![&*value, description] } });
        format!("{name} {}", said.map_or_else(|| "?".into(), |said| said.to_string()))
    });
    lines.push(format!("Files says: {}", said.join(", ")));
    lines
}

fn word(bytes: &[std::ffi::c_char]) -> String {
    // SAFETY: the system ends its texts with a zero.
    unsafe { CStr::from_ptr(bytes.as_ptr()) }.to_string_lossy().into_owned()
}

fn drive(folder: &Path, home: &Path) -> Option<Drive> {
    let facts = rustix::fs::statfs(folder).ok()?;
    #[allow(clippy::cast_sign_loss, reason = "a single bit")]
    let flag = |flag: libc::c_int| facts.f_flags & flag as u32 != 0;
    let root = word(&facts.f_mntonname);
    Some(Drive {
        inside: rustix::fs::statfs(home).is_ok_and(|own| word(&own.f_mntonname) == root),
        root: root.into(), format: word(&facts.f_fstypename),
        piece: facts.f_bsize.into(), pieces: facts.f_blocks, free_pieces: facts.f_bavail,
        read_only: flag(libc::MNT_RDONLY), local: flag(libc::MNT_LOCAL),
    })
}

/// What the person may choose in Apple's dialog.
pub enum Wanted {
    /// Folders and drives, used where they are.
    Folders,
    /// Files with these endings, as copies. iPadOS fetches the ones that are only in a cloud first.
    Copies(Vec<String>),
}

type Answer = Vec<Retained<NSURL>>;

define_class!(
    // SAFETY: NSObject has no rules for classes that build on it, and `Waiter` has no `Drop`.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = Cell<Option<Sender<Answer>>>]
    struct Waiter;

    // SAFETY: no rules.
    unsafe impl NSObjectProtocol for Waiter {}

    // SAFETY: the methods have the shape that Apple gives them.
    unsafe impl UIDocumentPickerDelegate for Waiter {
        #[unsafe(method(documentPicker:didPickDocumentsAtURLs:))]
        fn picked(&self, _picker: &UIDocumentPickerViewController, urls: &NSArray<NSURL>) { self.answer(urls.to_vec()); }

        #[unsafe(method(documentPickerWasCancelled:))]
        fn cancelled(&self, _picker: &UIDocumentPickerViewController) { self.answer(Vec::new()); }
    }
);

impl Waiter {
    fn new(answer: Sender<Answer>, main: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(main).set_ivars(Cell::new(Some(answer)));
        // SAFETY: NSObject's `init` takes nothing and gives the object back.
        unsafe { msg_send![super(this), init] }
    }

    fn answer(&self, urls: Answer) {
        if let Some(answer) = self.ivars().take() { let _ = answer.send(urls); }
    }
}

thread_local! {
    /// The dialog on the screen. It does not keep its delegate alive, so this does.
    static OPEN: RefCell<Option<(Retained<UIDocumentPickerViewController>, Retained<Waiter>)>> = const { RefCell::new(None) };
}

/// Shows Apple's dialog and waits for the person, so never call it from the main thread. Empty when they cancelled.
pub fn choose(window: &WebviewWindow, wanted: Wanted, several: bool) -> Vec<Retained<NSURL>> {
    show(window, move |main| {
        let picker = match wanted {
            Wanted::Folders => {
                // SAFETY: a type that the framework defines.
                let folder = unsafe { UTTypeFolder };
                UIDocumentPickerViewController::initForOpeningContentTypes(UIDocumentPickerViewController::alloc(main), &NSArray::from_slice(&[folder]))
            }
            Wanted::Copies(endings) => {
                let mut types: Vec<_> = endings.iter().filter_map(|ending| UTType::typeWithFilenameExtension(&NSString::from_str(ending))).collect();
                // SAFETY: a type that the framework defines. It stands for every file.
                if types.is_empty() { types.push(unsafe { UTTypeItem }.retain()); }
                UIDocumentPickerViewController::initForOpeningContentTypes_asCopy(UIDocumentPickerViewController::alloc(main), &NSArray::from_retained_slice(&types), true)
            }
        };
        picker.setAllowsMultipleSelection(several);
        picker.setShouldShowFileExtensions(true);
        picker
    })
}

/// Shows Apple's dialog for keeping a file, and waits. The person chooses the place and the name. `false` when they cancelled.
pub fn hand_over(window: &WebviewWindow, file: &Path) -> bool {
    let Some(url) = NSURL::from_file_path(file) else { return false };
    !show(window, move |main| UIDocumentPickerViewController::initForExportingURLs_asCopy(UIDocumentPickerViewController::alloc(main), &NSArray::from_retained_slice(&[url]), true)).is_empty()
}

fn show(window: &WebviewWindow, make: impl FnOnce(MainThreadMarker) -> Retained<UIDocumentPickerViewController> + Send + 'static) -> Vec<Retained<NSURL>> {
    let (send, answer) = channel();
    let asked = window.with_webview(move |page| {
        let Some(main) = MainThreadMarker::new() else { return };
        // SAFETY: Tauri gives the controller that shows the page, or null.
        let Some(page) = (unsafe { Retained::retain(page.view_controller().cast::<UIViewController>()) }) else { return };
        OPEN.with_borrow_mut(|open| {
            // A second tap while the dialog comes up. The first one goes on, and this one counts as cancelled.
            if open.as_ref().is_some_and(|(picker, _)| picker.presentingViewController().is_some()) { return; }
            let (picker, waiter) = (make(main), Waiter::new(send, main));
            picker.setDelegate(Some(ProtocolObject::from_ref(&*waiter)));
            // Over the whole page, so that it closes only with its own buttons, which both answer.
            picker.setModalPresentationStyle(UIModalPresentationStyle::FullScreen);
            topmost(page).presentViewController_animated_completion(&picker, true, None);
            *open = Some((picker, waiter));
        });
    });
    if let Err(error) = asked { tracing::warn!(%error, "could not show Apple's dialog"); return Vec::new(); }
    // Without an answer the dialog never came up, or another one was there first.
    let Ok(urls) = answer.recv() else { return Vec::new() };
    // It answers first and closes then. Until it has left the screen, iPadOS shows nothing else that the app wants to say.
    for _ in 0..50 {
        let (send, closed) = channel();
        let asked = window.run_on_main_thread(move || {
            let gone = OPEN.with_borrow(|open| open.as_ref().is_none_or(|(picker, _)| picker.presentingViewController().is_none()));
            if gone { OPEN.take(); }
            let _ = send.send(gone);
        });
        if asked.is_err() || closed.recv().unwrap_or(true) { break; }
        std::thread::sleep(Duration::from_millis(50));
    }
    urls
}

/// iPadOS shows a dialog only on top of the one that is there already.
fn topmost(mut controller: Retained<UIViewController>) -> Retained<UIViewController> {
    while let Some(next) = controller.presentedViewController().filter(|next| !next.isBeingDismissed()) { controller = next; }
    controller
}
