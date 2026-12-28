#include "libcflat.h"
#include "vm.h"
#include "processor.h"
#include "asm/page.h"

/* invlpg of one address in a 4 MB page must invalidate the translation of the
 * whole page, not only of the 4 KiB around that address. */

#define OFF_A 0x000000u
#define OFF_B 0x200000u
#define SENT_A1 0xA1A1A1A1u
#define SENT_B1 0xB1B1B1B1u
#define SENT_A2 0xA2A2A2A2u
#define SENT_B2 0xB2B2B2B2u

int main(void)
{
    setup_vm();

    unsigned long *cr3 = phys_to_virt(read_cr3());

    /* two 4 MB frames */
    void *f1 = alloc_pages(10);
    void *f2 = alloc_pages(10);
    if (!f1 || !f2) {
        report("could not allocate two 4 MB frames", false);
        return report_summary();
    }
    unsigned long p1 = virt_to_phys(f1);
    unsigned long p2 = virt_to_phys(f2);
    printf("f1 phys=%lx  f2 phys=%lx\n", p1, p2);

    *(volatile u32 *)((char *)f1 + OFF_A) = SENT_A1;
    *(volatile u32 *)((char *)f1 + OFF_B) = SENT_B1;
    *(volatile u32 *)((char *)f2 + OFF_A) = SENT_A2;
    *(volatile u32 *)((char *)f2 + OFF_B) = SENT_B2;

    char *v = (char *)0xA0000000u;
    install_large_page(cr3, p1, v);

    /* access the page at two offsets */
    u32 a_before = *(volatile u32 *)(v + OFF_A);
    u32 b_before = *(volatile u32 *)(v + OFF_B);
    report("baseline: large page resolves to frame f1",
           a_before == SENT_A1 && b_before == SENT_B1);

    /* remap the page to f2 and invalidate it through offset A only */
    unsigned long *pde = get_pte_level(cr3, v, 2);
    *pde = p2 | PT_PRESENT_MASK | PT_WRITABLE_MASK | PT_USER_MASK | PT_PAGE_SIZE_MASK;
    invlpg(v + OFF_A);

    u32 a_after = *(volatile u32 *)(v + OFF_A);
    u32 b_after = *(volatile u32 *)(v + OFF_B);
    printf("after remap + invlpg(A): A=%x (want %x)  B=%x (want %x)\n",
           a_after, SENT_A2, b_after, SENT_B2);

    report("explicitly invalidated sub-page A sees new frame", a_after == SENT_A2);

    report("sibling sub-page B flushed by invlpg of the large page",
           b_after == SENT_B2);

    return report_summary();
}
