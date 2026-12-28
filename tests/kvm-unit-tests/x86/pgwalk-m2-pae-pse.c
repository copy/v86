#include "libcflat.h"
#include "vm.h"
#include "processor.h"
#include "asm/page.h"

/* Under PAE, a PDE with PS=1 maps a 2 MB page regardless of CR4.PSE.
 *
 * The first entry of the 2 MB frame looks like a present PTE pointing at a decoy
 * frame, so that wrongly treating the frame as a page table reads the decoy
 * instead of faulting. */

#ifndef X86_CR0_PG
#define X86_CR0_PG 0x80000000
#endif

#define HUGE_VADDR  0x20000000u
#define PTEST_PHYS  0x02000000u
#define DECOY_PHYS  0x03000000u
#define DECOY_MARK  0xDEC0DEC0u
/* looks like a present PTE pointing at the decoy */
#define HUGE_CONTENT (DECOY_PHYS | 0x7u)

static uint64_t pae_pdpt[4] __attribute__((aligned(0x20)));
static uint64_t pae_pd0[512] __attribute__((aligned(0x1000)));
static uint64_t pae_pts[32 * 512] __attribute__((aligned(0x1000)));

static bool is_pae_supported(void)
{
    struct cpuid c = cpuid(1);
    return c.d & (1 << 6);
}

int main(void)
{
    setup_vm();

    if (!is_pae_supported()) {
        report_skip("PAE not supported");
        return report_summary();
    }

    *(volatile u32 *)DECOY_PHYS = DECOY_MARK;
    *(volatile u32 *)PTEST_PHYS = HUGE_CONTENT;
    *(volatile u32 *)(PTEST_PHYS + 4) = 0;

    /* 4 KiB identity mapping for 0..64 MB and one 2 MB page */
    for (int pdi = 0; pdi < 32; pdi++) {
        pae_pd0[pdi] = (uint32_t)&pae_pts[pdi * 512] |
                       PT_PRESENT_MASK | PT_WRITABLE_MASK | PT_USER_MASK;
        for (int pti = 0; pti < 512; pti++)
            pae_pts[pdi * 512 + pti] = ((uint64_t)pdi * 0x200000 + (uint64_t)pti * 0x1000) |
                                       PT_PRESENT_MASK | PT_WRITABLE_MASK | PT_USER_MASK;
    }
    pae_pd0[HUGE_VADDR >> 21] = (uint64_t)PTEST_PHYS |
                                PT_PRESENT_MASK | PT_WRITABLE_MASK | PT_USER_MASK | PT_PAGE_SIZE_MASK;
    pae_pdpt[0] = (uint32_t)pae_pd0 | PT_PRESENT_MASK;
    pae_pdpt[1] = pae_pdpt[2] = pae_pdpt[3] = 0;

    /* switch to PAE with CR4.PSE cleared */
    write_cr0(read_cr0() & ~X86_CR0_PG);
    write_cr4((read_cr4() & ~X86_CR4_PSE) | X86_CR4_PAE);
    write_cr3((uint32_t)pae_pdpt);
    write_cr0(read_cr0() | X86_CR0_PG);
    printf("PAE enabled, CR4=%lx (PSE clear, PAE set)\n", read_cr4());

    u32 got = *(volatile u32 *)HUGE_VADDR;
    printf("2 MB page read, PSE clear: got %x (true %x, decoy %x)\n",
           got, HUGE_CONTENT, DECOY_MARK);
    report("PAE 2 MB huge page maps without CR4.PSE", got == HUGE_CONTENT);

    *(volatile u32 *)PTEST_PHYS = HUGE_CONTENT;
    write_cr4(read_cr4() | X86_CR4_PSE);
    invlpg((void *)HUGE_VADDR);
    u32 got2 = *(volatile u32 *)HUGE_VADDR;
    printf("2 MB page read, PSE set:   got %x\n", got2);
    report("control: PAE 2 MB huge page maps with CR4.PSE", got2 == HUGE_CONTENT);

    return report_summary();
}
