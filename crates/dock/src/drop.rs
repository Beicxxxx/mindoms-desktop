//! File drops on the Dock (DK-40 to DK-43), through OLE drag and drop on the background
//! window.

use std::cell::RefCell;

use mindoms_core::geometry::Point;
use windows::core::{implement, Ref, Result};
use windows::Win32::Foundation::{HWND, POINTL};
use windows::Win32::System::Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium, CF_HDROP, DROPEFFECT,
    DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

use crate::dock::with;
use crate::input::DropKind;

fn files_of(data: &IDataObject) -> Vec<String> {
    let fmt = FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    let mut out = Vec::new();
    // SAFETY: the medium is released below; the HDROP is only read in between.
    unsafe {
        let Ok(mut medium) = data.GetData(&fmt) else {
            return out;
        };
        let hdrop = HDROP(medium.u.hGlobal.0);
        let n = DragQueryFileW(hdrop, u32::MAX, None);
        for i in 0..n {
            let len = DragQueryFileW(hdrop, i, None) as usize;
            let mut buf = vec![0u16; len + 1];
            DragQueryFileW(hdrop, i, Some(&mut buf));
            out.push(String::from_utf16_lossy(&buf[..len]));
        }
        ReleaseStgMedium(&mut medium);
    }
    out
}

fn effect(k: &DropKind) -> DROPEFFECT {
    match k {
        DropKind::Trash => DROPEFFECT_MOVE,
        DropKind::OpenWith(_) => DROPEFFECT_COPY,
        DropKind::Pin | DropKind::PinFolder => DROPEFFECT_LINK,
        DropKind::None => DROPEFFECT_NONE,
    }
}

#[implement(IDropTarget)]
struct Target {
    files: std::sync::Mutex<Vec<String>>,
}

impl Target {
    fn over(&self, pt: &POINTL, pdweffect: *mut DROPEFFECT) {
        let files = self.files.lock().map(|f| f.clone()).unwrap_or_default();
        let k = with(|a| a.drop_effect(Point::new(pt.x, pt.y), &files)).unwrap_or(DropKind::None);
        if !pdweffect.is_null() {
            // SAFETY: OLE passes a valid pointer.
            unsafe { *pdweffect = effect(&k) };
        }
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        let files = data.as_ref().map(files_of).unwrap_or_default();
        if let Ok(mut f) = self.files.lock() {
            *f = files;
        }
        self.over(pt, pdweffect);
        Ok(())
    }

    fn DragOver(
        &self,
        _keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.over(pt, pdweffect);
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        with(|a| a.drop_leave());
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        let files = data.as_ref().map(files_of).unwrap_or_default();
        self.over(pt, pdweffect);
        let p = Point::new(pt.x, pt.y);
        // Run after OLE returns, so the source app is not kept waiting on our work.
        DEFERRED.with(|d| *d.borrow_mut() = Some((p, files)));
        crate::post_drop();
        Ok(())
    }
}

thread_local! {
    static DEFERRED: RefCell<Option<(Point, Vec<String>)>> = const { RefCell::new(None) };
}

/// Run a drop queued by [`Target::Drop`].
pub fn run_deferred() {
    if let Some((p, files)) = DEFERRED.with(|d| d.borrow_mut().take()) {
        with(|a| a.drop_files(p, files));
    }
}

/// Accept file drops on `h`. OLE must be initialized on this thread.
pub fn register(h: HWND) {
    let t: IDropTarget = Target {
        files: std::sync::Mutex::new(Vec::new()),
    }
    .into();
    // SAFETY: our own window; OLE keeps a reference to the target.
    if let Err(e) = unsafe { RegisterDragDrop(h, &t) } {
        tracing::warn!("cannot accept file drops: {e}");
    }
}
