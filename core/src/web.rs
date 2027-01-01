//! What the web build's page needs besides the C interface: memory to put arguments in
//! (frontend/src/web/core.ts).

#[unsafe(no_mangle)]
pub extern "C" fn gc_alloc(n: usize) -> *mut u8 {
    // 8-byte aligned, so that counts and pointers can be written at the start.
    Box::into_raw(vec![0u64; n.div_ceil(8)].into_boxed_slice()) as *mut u8
}

/// # Safety
/// p came from gc_alloc(n).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_dealloc(p: *mut u8, n: usize) {
    let words = std::ptr::slice_from_raw_parts_mut(p as *mut u64, n.div_ceil(8));
    drop(unsafe { Box::from_raw(words) });
}
