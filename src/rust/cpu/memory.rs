mod ext {
    #[link(wasm_import_module = "env")]
    extern "C" {
        pub fn vga_memory_read8(addr: u32) -> i32;
        pub fn vga_memory_write8(addr: u32, value: i32);
    }
}

use crate::cpu::apic;
use crate::cpu::cpu::{
    handle_irqs_not_in_jit, reg128, APIC_MEM_ADDRESS, APIC_MEM_SIZE, IOAPIC_MEM_ADDRESS,
    IOAPIC_MEM_SIZE,
};
use crate::cpu::global_pointers::memory_size;
use crate::cpu::ioapic;
use crate::cpu::vga;
use crate::jit;
use crate::page::Page;

use std::alloc;
use std::ptr;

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
pub fn svga_allocate_memory(size: u32) -> u32 {
    unsafe {
        dbg_assert!(vga_mem8.is_null());
    };
    let layout = alloc::Layout::from_size_align(size as usize, 0x1000).unwrap();
    let ptr = unsafe { alloc::alloc(layout) };
    dbg_assert!(
        size.is_multiple_of(1 << 12 << 6),
        "size not aligned to dirty_bitmap"
    );
    unsafe {
        vga_mem8 = ptr;
        vga_memory_size = size;
        vga::set_dirty_bitmap_size(size >> 12 >> 6);
    };
    ptr as u32
}

unsafe fn reallocate_rom(rom: &mut *mut u8, rom_size: &mut u32, size: u32) -> u32 {
    if !rom.is_null() {
        let layout = alloc::Layout::from_size_align(*rom_size as usize, 1).unwrap();
        alloc::dealloc(*rom, layout);
        *rom = ptr::null_mut();
        *rom_size = 0;
    }
    if size != 0 {
        let layout = alloc::Layout::from_size_align(size as usize, 1).unwrap();
        *rom = alloc::alloc(layout);
        *rom_size = size;
    }
    *rom as u32
}

// newer versions of seabios load the vga bios from the pci rom address (see vga.js)
#[allow(non_upper_case_globals)]
static mut vga_option_rom: *mut u8 = ptr::null_mut();
#[allow(non_upper_case_globals)]
static mut vga_option_rom_size: u32 = 0;

#[no_mangle]
pub unsafe fn allocate_vga_option_rom(size: u32) -> u32 {
    dbg_assert!(size <= VGA_OPTION_ROM_MAPPED_SIZE);
    reallocate_rom(
        &mut *ptr::addr_of_mut!(vga_option_rom),
        &mut *ptr::addr_of_mut!(vga_option_rom_size),
        size,
    )
}

#[allow(non_upper_case_globals)]
static mut bios_rom: *mut u8 = ptr::null_mut();
#[allow(non_upper_case_globals)]
static mut bios_rom_size: u32 = 0;

#[no_mangle]
pub unsafe fn allocate_bios_rom(size: u32) -> u32 {
    dbg_assert!(size <= BIOS_HIGH_ALIAS_SIZE);
    reallocate_rom(
        &mut *ptr::addr_of_mut!(bios_rom),
        &mut *ptr::addr_of_mut!(bios_rom_size),
        size,
    )
}

#[no_mangle]
pub fn in_mapped_range(addr: u32) -> bool {
    return addr >= 0xA0000 && addr < 0xC0000 || addr >= unsafe { *memory_size };
}

const VGA_MEMORY_ADDRESS: u32 = 0xA0000;
const VGA_MEMORY_SIZE: u32 = 0x20000;
fn in_vga_memory(addr: u32) -> bool {
    addr >= VGA_MEMORY_ADDRESS && addr < VGA_MEMORY_ADDRESS + VGA_MEMORY_SIZE
}

pub const VGA_LFB_ADDRESS: u32 = 0xE0000000;
pub fn in_svga_lfb(addr: u32) -> bool {
    addr >= VGA_LFB_ADDRESS && addr <= unsafe { VGA_LFB_ADDRESS + (vga_memory_size - 1) }
}

const VGA_OPTION_ROM_ADDRESS: u32 = 0xFEB00000;
const VGA_OPTION_ROM_MAPPED_SIZE: u32 = 0x100000;
fn in_vga_option_rom(addr: u32) -> bool {
    addr >= VGA_OPTION_ROM_ADDRESS && addr < VGA_OPTION_ROM_ADDRESS + VGA_OPTION_ROM_MAPPED_SIZE
}

fn in_ioapic_mmio_range(addr: u32) -> bool {
    addr >= IOAPIC_MEM_ADDRESS && addr < IOAPIC_MEM_ADDRESS + IOAPIC_MEM_SIZE
}

fn in_apic_mmio_range(addr: u32) -> bool {
    addr >= APIC_MEM_ADDRESS && addr < APIC_MEM_ADDRESS + APIC_MEM_SIZE
}

pub fn in_apic_or_ioapic_mmio_range(addr: u32) -> bool {
    in_apic_mmio_range(addr) || in_ioapic_mmio_range(addr)
}

// seabios expects the bios to be mapped to 0xFFF00000 also
const BIOS_HIGH_ALIAS_ADDRESS: u32 = 0xFFF00000;
const BIOS_HIGH_ALIAS_SIZE: u32 = 0x100000;
fn in_bios_high_alias(addr: u32) -> bool { addr >= BIOS_HIGH_ALIAS_ADDRESS }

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
            ptr::read_unaligned(vga_mem8.offset((addr - VGA_LFB_ADDRESS) as isize) as *const i64)
        }
        else {
            read32s(addr) as i64 | (read32s(addr + 4) as i64) << 32
        }
    }
    else {
        ptr::read_unaligned(mem8.offset(addr as isize) as *const i64)
    }
}

pub unsafe fn read128(addr: u32) -> reg128 {
    if in_mapped_range(addr) {
        if in_svga_lfb(addr) {
            ptr::read_unaligned(vga_mem8.offset((addr - VGA_LFB_ADDRESS) as isize) as *const reg128)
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
    if in_mapped_range(addr) {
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
    if in_mapped_range(addr) {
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
    if in_mapped_range(addr) {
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
        vga_mem8.offset((dst_addr - VGA_LFB_ADDRESS) as isize),
        count as usize,
    )
}

#[inline(never)]
fn mmap_read8(addr: u32) -> i32 {
    if in_svga_lfb(addr) {
        unsafe { *vga_mem8.offset((addr - VGA_LFB_ADDRESS) as isize) as i32 }
    }
    else if in_vga_memory(addr) {
        unsafe { ext::vga_memory_read8(addr) }
    }
    else if in_apic_mmio_range(addr) {
        apic::read32((addr - APIC_MEM_ADDRESS) & !3) as i32 >> 8 * (addr & 3) & 0xFF
    }
    else if in_ioapic_mmio_range(addr) {
        ioapic::read32((addr - IOAPIC_MEM_ADDRESS) & !3) as i32 >> 8 * (addr & 3) & 0xFF
    }
    else if in_vga_option_rom(addr) {
        let offset = addr - VGA_OPTION_ROM_ADDRESS;
        if offset < unsafe { vga_option_rom_size } {
            unsafe { *vga_option_rom.offset(offset as isize) as i32 }
        }
        else {
            0
        }
    }
    else if in_bios_high_alias(addr) {
        let size = unsafe { bios_rom_size };
        let start = size.wrapping_neg();
        let offset = addr.wrapping_sub(start);
        if offset < size {
            unsafe { *bios_rom.offset(offset as isize) as i32 }
        }
        else {
            0xFF
        }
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
            ptr::read_unaligned(vga_mem8.offset((addr - VGA_LFB_ADDRESS) as isize) as *const u16)
                as i32
        }
    }
    else {
        mmap_read8(addr) | mmap_read8(addr + 1) << 8
    }
}

#[inline(never)]
fn mmap_read32(addr: u32) -> i32 {
    if in_svga_lfb(addr) {
        unsafe {
            ptr::read_unaligned(vga_mem8.offset((addr - VGA_LFB_ADDRESS) as isize) as *const i32)
        }
    }
    else if in_apic_mmio_range(addr) {
        apic::read32(addr - APIC_MEM_ADDRESS) as i32
    }
    else if in_ioapic_mmio_range(addr) {
        ioapic::read32(addr - IOAPIC_MEM_ADDRESS) as i32
    }
    else {
        mmap_read8(addr)
            | mmap_read8(addr + 1) << 8
            | mmap_read8(addr + 2) << 16
            | mmap_read8(addr + 3) << 24
    }
}

#[inline(never)]
pub unsafe fn mmap_write8(addr: u32, value: i32) {
    dbg_assert!(value >= 0 && value <= 0xFF);
    if in_svga_lfb(addr) {
        vga::mark_dirty(addr);
        *vga_mem8.offset((addr - VGA_LFB_ADDRESS) as isize) = value as u8
    }
    else if in_vga_memory(addr) {
        ext::vga_memory_write8(addr, value)
    }
    else if in_vga_option_rom(addr) {
        dbg_assert!(false, "Unexpected write to VGA rom");
    }
    else if in_bios_high_alias(addr) {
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
            vga_mem8.offset((addr - VGA_LFB_ADDRESS) as isize) as *mut u16,
            value as u16,
        )
    }
    else {
        mmap_write8(addr, value & 0xFF);
        mmap_write8(addr + 1, value >> 8 & 0xFF);
    }
}

#[inline(never)]
pub unsafe fn mmap_write32(addr: u32, value: i32) {
    if in_svga_lfb(addr) {
        vga::mark_dirty(addr);
        ptr::write_unaligned(
            vga_mem8.offset((addr - VGA_LFB_ADDRESS) as isize) as *mut i32,
            value,
        )
    }
    else if in_apic_mmio_range(addr) {
        apic::write32(addr - APIC_MEM_ADDRESS, value as u32);
        handle_irqs_not_in_jit()
    }
    else if in_ioapic_mmio_range(addr) {
        ioapic::write32(addr - IOAPIC_MEM_ADDRESS, value as u32);
        handle_irqs_not_in_jit()
    }
    else {
        mmap_write8(addr, value & 0xFF);
        mmap_write8(addr + 1, value >> 8 & 0xFF);
        mmap_write8(addr + 2, value >> 16 & 0xFF);
        mmap_write8(addr + 3, value >> 24 & 0xFF);
    }
}

#[inline(never)]
pub unsafe fn mmap_write64(addr: u32, value: u64) {
    if in_svga_lfb(addr) {
        vga::mark_dirty(addr);
        ptr::write_unaligned(
            vga_mem8.offset((addr - VGA_LFB_ADDRESS) as isize) as *mut u64,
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
            vga_mem8.offset((addr - VGA_LFB_ADDRESS) as isize) as *mut u64,
            v0,
        );
        ptr::write_unaligned(
            vga_mem8.offset((addr - VGA_LFB_ADDRESS + 8) as isize) as *mut u64,
            v1,
        )
    }
    else {
        mmap_write64(addr, v0);
        mmap_write64(addr + 8, v1);
    }
}
