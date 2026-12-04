//! Plain C-ABI wrapper so the engine runs in a browser worker without wasm-bindgen.
//!
//! Protocol (see js/sculpta.mjs):
//!   ptr = sculpta_alloc(len); write UTF-8 script at ptr
//!   ok  = sculpta_eval(ptr, len, coarse)       -> 1 ok, 0 error; result kept until next eval
//!   sculpta_text_ptr()/sculpta_text_len()      -> stats text or error message
//!   n   = sculpta_glb()                        -> bytes at sculpta_out_ptr(), length n
//!   n   = sculpta_render(size, view_mask)      -> PNG bytes at sculpta_out_ptr()
//!   n   = sculpta_poses(size)                  -> PNG bytes at sculpta_out_ptr()
//!   sculpta_free(ptr, len)

use sculpta::render::View;
use std::cell::RefCell;

thread_local! {
    static SCENE: RefCell<Option<sculpta::Scene>> = const { RefCell::new(None) };
    static TEXT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static OUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

#[no_mangle]
pub extern "C" fn sculpta_alloc(len: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len.max(1));
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

/// # Safety
/// `ptr`/`len` must come from `sculpta_alloc`.
#[no_mangle]
pub unsafe extern "C" fn sculpta_free(ptr: *mut u8, len: usize) {
    drop(Vec::from_raw_parts(ptr, 0, len.max(1)));
}

/// # Safety
/// `ptr` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn sculpta_eval(ptr: *const u8, len: usize, coarse: f64) -> i32 {
    let src = String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len)).into_owned();
    let opts = sculpta::BuildOpts { voxel_scale: if coarse > 0.0 { coarse } else { 1.0 }, ..Default::default() };
    match sculpta::eval(&src, &opts) {
        Ok(scene) => {
            TEXT.with(|t| *t.borrow_mut() = scene.stats().into_bytes());
            SCENE.with(|s| *s.borrow_mut() = Some(scene));
            1
        }
        Err(e) => {
            TEXT.with(|t| *t.borrow_mut() = e.into_bytes());
            SCENE.with(|s| *s.borrow_mut() = None);
            0
        }
    }
}

#[no_mangle]
pub extern "C" fn sculpta_text_ptr() -> *const u8 {
    TEXT.with(|t| t.borrow().as_ptr())
}

#[no_mangle]
pub extern "C" fn sculpta_text_len() -> usize {
    TEXT.with(|t| t.borrow().len())
}

#[no_mangle]
pub extern "C" fn sculpta_out_ptr() -> *const u8 {
    OUT.with(|o| o.borrow().as_ptr())
}

fn with_scene(f: impl FnOnce(&sculpta::Scene) -> Vec<u8>) -> usize {
    let bytes = SCENE.with(|s| s.borrow().as_ref().map(f));
    match bytes {
        Some(b) => {
            let n = b.len();
            OUT.with(|o| *o.borrow_mut() = b);
            n
        }
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn sculpta_glb() -> usize {
    with_scene(sculpta::export::glb)
}

/// view_mask bits: 1 side, 2 front, 4 top, 8 iso, 16 back (0 = the default quad view)
#[no_mangle]
pub extern "C" fn sculpta_render(size: usize, view_mask: u32) -> usize {
    let all = [(1, View::Side), (2, View::Front), (4, View::Top), (8, View::Iso), (16, View::Back)];
    let mask = if view_mask == 0 { 15 } else { view_mask };
    let views: Vec<View> = all.iter().filter(|(b, _)| mask & b != 0).map(|(_, v)| *v).collect();
    with_scene(|s| sculpta::render_views(s, &views, size, &[]))
}

#[no_mangle]
pub extern "C" fn sculpta_poses(size: usize) -> usize {
    with_scene(|s| sculpta::render_poses(s, View::Side, size))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        let src = b"body = sphere(1)";
        unsafe {
            let p = sculpta_alloc(src.len());
            std::ptr::copy_nonoverlapping(src.as_ptr(), p, src.len());
            assert_eq!(sculpta_eval(p, src.len(), 2.0), 1);
            sculpta_free(p, src.len());
        }
        assert!(sculpta_glb() > 100);
        assert!(sculpta_render(256, 0) > 100);
    }
}
