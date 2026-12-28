#include "libcflat.h"
#include "vm.h"
#include "processor.h"
#include "asm/page.h"

/* CR3 bits 3 (PWT) and 4 (PCD) are not part of the page-directory address.
 *
 * A decoy page is mapped two PDEs after the test page, so that using PWT as an
 * address bit (+8 bytes) reads the decoy instead of faulting. */

#ifndef X86_CR4_PGE
#define X86_CR4_PGE 0x00000080
#endif
#ifndef PT_GLOBAL_MASK
#define PT_GLOBAL_MASK (1ull << 8)
#endif
#define CR3_PWT (1ul << 3)
#define LARGE_FLAGS (PT_PRESENT_MASK | PT_WRITABLE_MASK | PT_USER_MASK | \
                     PT_PAGE_SIZE_MASK | PT_GLOBAL_MASK)

#define TEST_VADDR  0x90000000u
#define DECOY_VADDR 0x90800000u    /* 2 PDEs after TEST_VADDR */
#define SENTINEL   0x5E27121Du
#define DECOY      0xDEC0DEC0u

int main(void)
{
    setup_vm();

    unsigned long *cr3 = phys_to_virt(read_cr3());

    /* make the identity mapping global, so that it survives writes to CR3 */
    write_cr4(read_cr4() | X86_CR4_PGE);
    for (int i = 0; i < 16; i++)
        if (cr3[i] & PT_PRESENT_MASK)
            cr3[i] |= PT_GLOBAL_MASK;

    void *fr = alloc_pages(10);
    void *fd = alloc_pages(10);
    if (!fr || !fd) { report("alloc failed", false); return report_summary(); }
    *(volatile u32 *)fr = SENTINEL;
    *(volatile u32 *)fd = DECOY;

    cr3[TEST_VADDR  >> 22] = virt_to_phys(fr) | LARGE_FLAGS;
    cr3[DECOY_VADDR >> 22] = virt_to_phys(fd) | LARGE_FLAGS;

    unsigned long good_cr3 = read_cr3();
    write_cr3(good_cr3);
    u32 base_test  = *(volatile u32 *)TEST_VADDR;
    u32 base_decoy = *(volatile u32 *)DECOY_VADDR;
    report("baseline: test page reads sentinel, decoy reads decoy",
           base_test == SENTINEL && base_decoy == DECOY);

    write_cr3(good_cr3 | CR3_PWT);
    invlpg((void *)TEST_VADDR);
    u32 got = *(volatile u32 *)TEST_VADDR;
    write_cr3(good_cr3);

    printf("re-walk under CR3|PWT: got %x (sentinel %x, decoy %x)\n",
           got, SENTINEL, DECOY);
    report("CR3 PWT bit ignored for the page-directory base", got == SENTINEL);

    return report_summary();
}
