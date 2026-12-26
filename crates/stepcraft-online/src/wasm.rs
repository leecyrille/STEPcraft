//! What the server calls. Text goes in and JSON comes out through memory
//! the caller gets from [`alloc`]; an answer is a pointer to its length
//! (4 bytes, little endian) and the text. Both are given back with
//! [`dealloc`].

use stepcraft_chart::HashedChart;

/// `len` bytes to write to.
#[no_mangle]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    Box::leak(vec![0u8; len].into_boxed_slice()).as_mut_ptr()
}

/// Gives back `len` bytes at `ptr`.
///
/// # Safety
/// They must come from [`alloc`], or be an answer with its 4 length bytes.
#[no_mangle]
pub unsafe extern "C" fn dealloc(ptr: *mut u8, len: usize) {
    drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len)));
}

fn answer(v: Result<String, &str>) -> *mut u8 {
    let text = v.unwrap_or_else(|e| format!("{{\"error\":\"{e}\"}}"));
    let mut out = (text.len() as u32).to_le_bytes().to_vec();
    out.extend_from_slice(text.as_bytes());
    Box::leak(out.into_boxed_slice()).as_mut_ptr()
}

/// Judges a play. `chart`: the steps text; `play`: a [`crate::Judged`].
///
/// # Safety
/// Both must be memory from [`alloc`] of these lengths.
#[no_mangle]
pub unsafe extern "C" fn score(
    chart: *const u8,
    chart_len: usize,
    play: *const u8,
    play_len: usize,
) -> *mut u8 {
    let chart = std::slice::from_raw_parts(chart, chart_len);
    let play = std::slice::from_raw_parts(play, play_len);
    answer(crate::score_json(chart, play))
}
