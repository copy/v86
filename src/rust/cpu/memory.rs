mod ext {
    #[link(wasm_import_module = "env")]
    extern "C" {
        pub fn vga_memory_read8(addr: u32) -> i32;
        pub fn vga_memory_write8(addr: u32, value: i32);
    }
}

use crate::cpu::apic;
use crate::cpu::cpu::{handle_irqs_not_in_jit, reg128};
use crate::cpu::global_pointers::memory_size;
use crate::cpu::ioapic;
use crate::cpu::vga;
use crate::jit;
use crate::page::Page;

use std::alloc;
use std::ops::{Range, RangeInclusive};
use std::ptr;

pub const VGA_MEMORY: Range<u32> = 0xA0000..0xC0000;
// shadow ram, writes are controlled by the pam registers from pci.js
pub const BIOS_AREA: Range<u32> = 0xC0000..0x100000;
#[allow(non_upper_case_globals)]
static mut svga_lfb_range: Range<u32> = 0..0;
// size matches pci_rom_size in vga.js
pub const VGA_OPTION_ROM: Range<u32> = 0xFEB00000..0xFEB10000;
pub const IOAPIC: Range<u32> = 0xFEC00000..0xFEC00020;
pub const APIC: Range<u32> = 0xFEE00000..0xFEE01000;
// the bios ROM at the top of the address space, read-only (used by seabios)
pub const HIGH_BIOS: RangeInclusive<u32> = 0xFFFC0000..=0xFFFFFFFF;
const HIGH_BIOS_SIZE: usize = (*HIGH_BIOS.end() - *HIGH_BIOS.start()) as usize + 1;

const fn range_size(range: &Range<u32>) -> usize { (range.end - range.start) as usize }

#[allow(non_upper_case_globals)]
pub static mut mem8: *mut u8 = ptr::null_mut();

#[no_mangle]
pub fn allocate_memory(size: u32) -> u32 {
    unsafe {
        dbg_assert!(mem8.is_null());
    };
    dbg_log!("Allocate memory size={}m", size >> 20);
    let layout = alloc::Layout::from_size_align(size as usize, 0x1000).unwrap();
    let ptr = unsafe { alloc::alloc(layout) as u32 };
    unsafe {
        mem8 = ptr as *mut u8;
    };
    ptr
}

#[no_mangle]
pub unsafe fn zero_memory(addr: u32, size: u32) {
    ptr::write_bytes(mem8.offset(addr as isize), 0, size as usize);
}

#[no_mangle]
pub unsafe fn is_memory_zeroed(addr: u32, length: u32) -> bool {
    dbg_assert!(addr.is_multiple_of(8));
    dbg_assert!(length.is_multiple_of(8));
    for i in (addr..addr + length).step_by(8) {
        if *(mem8.offset(i as isize) as *const i64) != 0 {
            return false;
        }
    }
    return true;
}

#[allow(non_upper_case_globals)]
pub static mut vga_mem8: *mut u8 = ptr::null_mut();
#[allow(non_upper_case_globals)]
pub static mut vga_memory_size: u32 = 0;

#[no_mangle]
pub fn svga_allocate_memory(address: u32, size: u32) -> u32 {
    unsafe {
        dbg_assert!(vga_mem8.is_null());
    };
    dbg_assert!(size != 0 && address.checked_add(size).is_some());
    dbg_assert!(
        size.is_multiple_of(1 << 12 << 6),
        "size not aligned to dirty_bitmap"
    );
    let layout = alloc::Layout::from_size_align(size as usize, 0x1000).unwrap();
    let ptr = unsafe { alloc::alloc(layout) };
    unsafe {
        vga_mem8 = ptr;
        vga_memory_size = size;
        svga_lfb_range = address..address + size;
        vga::set_dirty_bitmap_size(size >> 12 >> 6);
    };
    ptr as u32
}

#[allow(non_upper_case_globals)]
static mut vga_option_rom: [u8; range_size(&VGA_OPTION_ROM)] = [0; range_size(&VGA_OPTION_ROM)];

#[allow(non_upper_case_globals)]
static mut bios_rom: [u8; HIGH_BIOS_SIZE] = [0; HIGH_BIOS_SIZE];

#[no_mangle]
pub unsafe fn allocate_vga_option_rom(size: u32) -> u32 {
    let rom = ptr::addr_of_mut!(vga_option_rom) as *mut u8;
    // fill with 1 bits for the area that is not covered by the bios
    ptr::write_bytes(rom, 0xFF, range_size(&VGA_OPTION_ROM));
    if size as usize > range_size(&VGA_OPTION_ROM) {
        return 0;
    }
    rom as u32
}

#[no_mangle]
pub unsafe fn allocate_bios_rom(size: u32) -> u32 {
    let rom = ptr::addr_of_mut!(bios_rom) as *mut u8;
    // fill with 1 bits for the area that is not covered by the bios
    ptr::write_bytes(rom, 0xFF, HIGH_BIOS_SIZE);
    if size as usize > HIGH_BIOS_SIZE {
        return 0;
    }
    // from end
    rom as u32 + (HIGH_BIOS_SIZE - size as usize) as u32
}

#[no_mangle]
pub fn in_mapped_range(addr: u32) -> bool {
    VGA_MEMORY.contains(&addr) || addr >= unsafe { *memory_size }
}

pub fn in_mapped_range_for_write(addr: u32) -> bool {
    (VGA_MEMORY.start..BIOS_AREA.end).contains(&addr) || addr >= unsafe { *memory_size }
}

// pam registers of the host bridge (see pci.js)
#[allow(non_upper_case_globals)]
static mut pam: [u8; 7] = [0; 7];

#[no_mangle]
pub unsafe fn set_pam(pam0: u8, pam1: u8, pam2: u8, pam3: u8, pam4: u8, pam5: u8, pam6: u8) {
    pam = [pam0, pam1, pam2, pam3, pam4, pam5, pam6];
}

fn pam_write_enabled(addr: u32) -> bool {
    dbg_assert!(BIOS_AREA.contains(&addr));
    // pam0 bits 4-7: 0xF0000-0xFFFFF, pam1-6: 16k ranges from 0xC0000 (bits 0-3, then bits 4-7)
    let (index, shift) = if addr >= 0xF0000 {
        (0, 4)
    }
    else {
        let range = (addr - BIOS_AREA.start) >> 14;
        (1 + (range >> 1), (range & 1) * 4)
    };
    const WRITE_ENABLE: u8 = 2;
    unsafe { pam[index as usize] >> shift & WRITE_ENABLE != 0 }
}

pub fn svga_lfb() -> Range<u32> { unsafe { ptr::addr_of!(svga_lfb_range).read() } }

pub fn in_svga_lfb(addr: u32) -> bool { svga_lfb().contains(&addr) }

pub fn in_apic_or_ioapic_mmio_range(addr: u32) -> bool {
    APIC.contains(&addr) || IOAPIC.contains(&addr)
}

const LOG_UNMAPPED_ACCESS: bool = true;

#[no_mangle]
pub fn read8(addr: u32) -> i32 {
    if in_mapped_range(addr) {
        mmap_read8(addr)
    }
    else {
        read8_no_mmap_check(addr)
    }
}
pub fn read8_no_mmap_check(addr: u32) -> i32 { unsafe { *mem8.offset(addr as isize) as i32 } }

#[no_mangle]
pub fn read16(addr: u32) -> i32 {
    if in_mapped_range(addr) {
        mmap_read16(addr)
    }
    else {
        read16_no_mmap_check(addr)
    }
}
pub fn read16_no_mmap_check(addr: u32) -> i32 {
    unsafe { ptr::read_unaligned(mem8.offset(addr as isize) as *const u16) as i32 }
}

#[no_mangle]
pub fn read32s(addr: u32) -> i32 {
    if in_mapped_range(addr) {
        mmap_read32(addr)
    }
    else {
        read32_no_mmap_check(addr)
    }
}
pub fn read32_no_mmap_check(addr: u32) -> i32 {
    unsafe { ptr::read_unaligned(mem8.offset(addr as isize) as *const i32) }
}

pub unsafe fn read64s(addr: u32) -> i64 {
    if in_mapped_range(addr) {
        if in_svga_lfb(addr) {
            ptr::read_unaligned(vga_mem8.offset((addr - svga_lfb().start) as isize) as *const i64)
        }
        else {
            read32s(addr) as u32 as i64 | (read32s(addr + 4) as i64) << 32
        }
    }
    else {
        ptr::read_unaligned(mem8.offset(addr as isize) as *const i64)
    }
}

pub unsafe fn read128(addr: u32) -> reg128 {
    if in_mapped_range(addr) {
        if in_svga_lfb(addr) {
            ptr::read_unaligned(vga_mem8.offset((addr - svga_lfb().start) as isize) as *const reg128)
        }
        else {
            reg128 {
                i32: [
                    read32s(addr + 0),
                    read32s(addr + 4),
                    read32s(addr + 8),
                    read32s(addr + 12),
                ],
            }
        }
    }
    else {
        ptr::read_unaligned(mem8.offset(addr as isize) as *const reg128)
    }
}

#[no_mangle]
pub unsafe fn write8(addr: u32, value: i32) {
    if in_mapped_range_for_write(addr) {
        mmap_write8(addr, value & 0xFF);
    }
    else {
        jit::jit_dirty_page(Page::page_of(addr));
        write8_no_mmap_or_dirty_check(addr, value);
    };
}
pub unsafe fn write8_no_mmap_or_dirty_check(addr: u32, value: i32) {
    *mem8.offset(addr as isize) = value as u8
}

#[no_mangle]
pub unsafe fn write16(addr: u32, value: i32) {
    if in_mapped_range_for_write(addr) {
        mmap_write16(addr, value & 0xFFFF);
    }
    else {
        jit::jit_dirty_cache_small(addr, addr + 2);
        write16_no_mmap_or_dirty_check(addr, value);
    };
}
pub unsafe fn write16_no_mmap_or_dirty_check(addr: u32, value: i32) {
    ptr::write_unaligned(mem8.offset(addr as isize) as *mut u16, value as u16)
}

#[no_mangle]
pub unsafe fn write32(addr: u32, value: i32) {
    if in_mapped_range_for_write(addr) {
        mmap_write32(addr, value);
    }
    else {
        jit::jit_dirty_cache_small(addr, addr + 4);
        write32_no_mmap_or_dirty_check(addr, value);
    }
}
pub unsafe fn write32_no_mmap_or_dirty_check(addr: u32, value: i32) {
    ptr::write_unaligned(mem8.offset(addr as isize) as *mut i32, value)
}

pub unsafe fn write64_no_mmap_or_dirty_check(addr: u32, value: u64) {
    ptr::write_unaligned(mem8.offset(addr as isize) as *mut u64, value)
}

pub unsafe fn write128_no_mmap_or_dirty_check(addr: u32, value: reg128) {
    ptr::write_unaligned(mem8.offset(addr as isize) as *mut reg128, value)
}

pub unsafe fn memset_no_mmap_or_dirty_check(addr: u32, value: u8, count: u32) {
    ptr::write_bytes(mem8.offset(addr as isize), value, count as usize);
}

pub unsafe fn memcpy_no_mmap_or_dirty_check(src_addr: u32, dst_addr: u32, count: u32) {
    dbg_assert!(src_addr < *memory_size);
    dbg_assert!(dst_addr < *memory_size);
    ptr::copy(
        mem8.offset(src_addr as isize),
        mem8.offset(dst_addr as isize),
        count as usize,
    )
}

pub unsafe fn memcpy_into_svga_lfb(src_addr: u32, dst_addr: u32, count: u32) {
    dbg_assert!(src_addr < *memory_size);
    dbg_assert!(in_svga_lfb(dst_addr));
    dbg_assert!(Page::page_of(dst_addr) == Page::page_of(dst_addr + count - 1));
    vga::mark_dirty(dst_addr);
    ptr::copy_nonoverlapping(
        mem8.offset(src_addr as isize),
        vga_mem8.offset((dst_addr - svga_lfb().start) as isize),
        count as usize,
    )
}

#[inline(never)]
fn mmap_read8(addr: u32) -> i32 {
    if in_svga_lfb(addr) {
        unsafe { *vga_mem8.offset((addr - svga_lfb().start) as isize) as i32 }
    }
    else if VGA_MEMORY.contains(&addr) {
        unsafe { ext::vga_memory_read8(addr) }
    }
    else if APIC.contains(&addr) {
        apic::read32((addr - APIC.start) & !3) as i32 >> 8 * (addr & 3) & 0xFF
    }
    else if IOAPIC.contains(&addr) {
        ioapic::read32((addr - IOAPIC.start) & !3) as i32 >> 8 * (addr & 3) & 0xFF
    }
    else if VGA_OPTION_ROM.contains(&addr) {
        unsafe { vga_option_rom[(addr - VGA_OPTION_ROM.start) as usize] as i32 }
    }
    else if HIGH_BIOS.contains(&addr) {
        unsafe { bios_rom[(addr - HIGH_BIOS.start()) as usize] as i32 }
    }
    else {
        if LOG_UNMAPPED_ACCESS {
            dbg_log!("Read from unmapped memory space, addr={:x}", addr);
        }
        0xFF
    }
}

#[inline(never)]
fn mmap_read16(addr: u32) -> i32 {
    if in_svga_lfb(addr) {
        unsafe {
            ptr::read_unaligned(vga_mem8.offset((addr - svga_lfb().start) as isize) as *const u16)
                as i32
        }
    }
    else {
        read8(addr) | read8(addr + 1) << 8
    }
}

#[inline(never)]
fn mmap_read32(addr: u32) -> i32 {
    if in_svga_lfb(addr) {
        unsafe {
            ptr::read_unaligned(vga_mem8.offset((addr - svga_lfb().start) as isize) as *const i32)
        }
    }
    else if APIC.contains(&addr) {
        apic::read32(addr - APIC.start) as i32
    }
    else if IOAPIC.contains(&addr) {
        ioapic::read32(addr - IOAPIC.start) as i32
    }
    else {
        read8(addr) | read8(addr + 1) << 8 | read8(addr + 2) << 16 | read8(addr + 3) << 24
    }
}

#[inline(never)]
pub unsafe fn mmap_write8(addr: u32, value: i32) {
    dbg_assert!(value >= 0 && value <= 0xFF);
    if in_svga_lfb(addr) {
        vga::mark_dirty(addr);
        *vga_mem8.offset((addr - svga_lfb().start) as isize) = value as u8
    }
    else if VGA_MEMORY.contains(&addr) {
        ext::vga_memory_write8(addr, value)
    }
    else if BIOS_AREA.contains(&addr) {
        if pam_write_enabled(addr) {
            jit::jit_dirty_page(Page::page_of(addr));
            write8_no_mmap_or_dirty_check(addr, value);
        }
    }
    else if VGA_OPTION_ROM.contains(&addr) {
        dbg_assert!(false, "Unexpected write to VGA rom");
    }
    else if HIGH_BIOS.contains(&addr) {
        if LOG_UNMAPPED_ACCESS {
            dbg_log!(
                "Write to bios flash ignored, addr={:x} value={:x}",
                addr,
                value
            );
        }
    }
    else {
        if LOG_UNMAPPED_ACCESS {
            dbg_log!(
                "Write to unmapped memory space, addr={:x} value={:x}",
                addr,
                value
            );
        }
    }
}

#[inline(never)]
pub unsafe fn mmap_write16(addr: u32, value: i32) {
    if in_svga_lfb(addr) {
        vga::mark_dirty(addr);
        ptr::write_unaligned(
            vga_mem8.offset((addr - svga_lfb().start) as isize) as *mut u16,
            value as u16,
        )
    }
    else if BIOS_AREA.contains(&addr) && addr & 0xFFF <= 0x1000 - 2 {
        if pam_write_enabled(addr) {
            jit::jit_dirty_page(Page::page_of(addr));
            write16_no_mmap_or_dirty_check(addr, value);
        }
    }
    else {
        write8(addr, value & 0xFF);
        write8(addr + 1, value >> 8 & 0xFF);
    }
}

#[inline(never)]
pub unsafe fn mmap_write32(addr: u32, value: i32) {
    if in_svga_lfb(addr) {
        vga::mark_dirty(addr);
        ptr::write_unaligned(
            vga_mem8.offset((addr - svga_lfb().start) as isize) as *mut i32,
            value,
        )
    }
    else if APIC.contains(&addr) {
        apic::write32(addr - APIC.start, value as u32);
        handle_irqs_not_in_jit()
    }
    else if IOAPIC.contains(&addr) {
        ioapic::write32(addr - IOAPIC.start, value as u32);
        handle_irqs_not_in_jit()
    }
    else if BIOS_AREA.contains(&addr) && addr & 0xFFF <= 0x1000 - 4 {
        if pam_write_enabled(addr) {
            jit::jit_dirty_page(Page::page_of(addr));
            write32_no_mmap_or_dirty_check(addr, value);
        }
    }
    else {
        write8(addr, value & 0xFF);
        write8(addr + 1, value >> 8 & 0xFF);
        write8(addr + 2, value >> 16 & 0xFF);
        write8(addr + 3, value >> 24 & 0xFF);
    }
}

#[inline(never)]
pub unsafe fn mmap_write64(addr: u32, value: u64) {
    if in_svga_lfb(addr) {
        vga::mark_dirty(addr);
        ptr::write_unaligned(
            vga_mem8.offset((addr - svga_lfb().start) as isize) as *mut u64,
            value,
        )
    }
    else {
        mmap_write32(addr, value as i32);
        mmap_write32(addr + 4, (value >> 32) as i32);
    }
}

#[inline(never)]
pub unsafe fn mmap_write128(addr: u32, v0: u64, v1: u64) {
    if in_svga_lfb(addr) {
        vga::mark_dirty(addr);
        ptr::write_unaligned(
            vga_mem8.offset((addr - svga_lfb().start) as isize) as *mut u64,
            v0,
        );
        ptr::write_unaligned(
            vga_mem8.offset((addr - svga_lfb().start + 8) as isize) as *mut u64,
            v1,
        )
    }
    else {
        mmap_write64(addr, v0);
        mmap_write64(addr + 8, v1);
    }
}
