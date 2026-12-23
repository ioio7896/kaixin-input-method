//! Windows virtual keys. TSF handles configured shortcuts before calling these rules.
use crate::ffi_guard;

fn letter(vk: u32) -> bool {
    // Preserve the host's lower-case aliases except VK_F1..VK_F24.
    matches!(vk, 0x41..=0x5a | 0x61..=0x6f)
}

fn symbol_key(vk: u32) -> bool {
    matches!(vk, 0x30..=0x39 | 0xba..=0xc0 | 0xdb..=0xde | 0xe2)
}

#[no_mangle]
pub extern "C" fn kx_composition_key(vk: u32, ctrl: bool, alt: bool) -> bool {
    ffi_guard(false, || {
        if alt || ctrl {
            return !alt && matches!(vk, 0x25 | 0x27);
        }
        letter(vk) || symbol_key(vk) || matches!(vk, 8 | 9 | 13 | 27 | 0x20..=0x28 | 0x60..=0x6f)
    })
}

#[no_mangle]
pub extern "C" fn kx_temporary_english(
    vk: u32,
    shift: bool,
    caps: bool,
    shift_symbols: bool,
) -> bool {
    ffi_guard(false, || {
        (letter(vk) && (shift || caps)) || (shift_symbols && shift && symbol_key(vk))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifier_and_navigation_rules() {
        for vk in 0..=255 {
            assert!(!kx_composition_key(vk, false, true));
            assert!(!kx_composition_key(vk, true, true));
            assert_eq!(kx_composition_key(vk, true, false), vk == 37 || vk == 39);
        }
        for vk in [8, 9, 13, 27, 32, 33, 40, 48, 65, 96, 111, 186, 226] {
            assert!(kx_composition_key(vk, false, false));
        }
        for vk in [0, 16, 46, 112, 122, 135, 223, 255] {
            assert!(!kx_composition_key(vk, false, false));
        }
        assert!(kx_temporary_english(65, false, true, false));
        assert!(kx_temporary_english(90, true, false, false));
        for vk in [49, 186, 192, 219, 226] {
            assert!(!kx_temporary_english(vk, false, true, true));
            assert!(!kx_temporary_english(vk, true, false, false));
            assert!(kx_temporary_english(vk, true, false, true));
        }
    }
}
