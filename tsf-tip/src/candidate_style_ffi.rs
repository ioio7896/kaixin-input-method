#![no_std]

#[path = "../../crates/kaixin-common/src/candidate_style.rs"]
mod candidate_style;

// The native caller borrows a live UTF-8 string for the duration of each call.
#[no_mangle]
pub unsafe extern "C" fn srf_candidate_page_size(data: *const u8, len: usize) -> u32 {
    let bytes = unsafe { core::slice::from_raw_parts(data, len) };
    candidate_style::page_size(core::str::from_utf8(bytes).unwrap_or_default()) as u32
}

#[no_mangle]
pub unsafe extern "C" fn srf_candidate_horizontal(data: *const u8, len: usize) -> bool {
    let bytes = unsafe { core::slice::from_raw_parts(data, len) };
    candidate_style::horizontal(core::str::from_utf8(bytes).unwrap_or_default())
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    extern "C" {
        fn abort() -> !;
    }
    unsafe { abort() }
}
