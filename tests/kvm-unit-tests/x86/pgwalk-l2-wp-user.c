#include "libcflat.h"
#include "vm.h"
#include "processor.h"
#include "desc.h"
#include "asm/page.h"

/* With CR0.WP=0, a supervisor write to a read-only user page succeeds. A later
 * ring-3 write to the same page must still #PF. */

#ifndef CR0_WP
#define CR0_WP 0x00010000
#endif

#define TEST_VADDR 0x90000000u
#define KVALUE     0x4B4B4B4Bu
#define UVALUE     0x55555555u

extern tss32_t tss;
extern char l2_pf, l2_kentry;

static volatile int l2_fault;
static u32 l2_kernel_esp;
static unsigned char l2_user_stack[4096] __attribute__((aligned(16)));
static unsigned char l2_ring0_stack[4096] __attribute__((aligned(16)));

int main(void)
{
    setup_vm();

    unsigned long *cr3 = phys_to_virt(read_cr3());

    /* user-accessible, read-only page */
    void *frame = alloc_page();
    if (!frame) { report("alloc_page failed", false); return report_summary(); }
    *(volatile u32 *)frame = 0;
    install_page(cr3, virt_to_phys(frame), (void *)TEST_VADDR);
    unsigned long *pte = get_pte(cr3, (void *)TEST_VADDR);
    *pte = virt_to_phys(frame) | PT_PRESENT_MASK | PT_USER_MASK;
    invlpg((void *)TEST_VADDR);

    tss.ss0 = KERNEL_DS;
    tss.esp0 = (u32)(l2_ring0_stack + sizeof l2_ring0_stack);
    set_idt_entry(0x80, &l2_kentry, 3);
    set_idt_entry(14, &l2_pf, 0);

    write_cr0(read_cr0() & ~CR0_WP);
    *(volatile u32 *)TEST_VADDR = KVALUE;
    report("supervisor override write succeeds with WP=0", *(volatile u32 *)TEST_VADDR == KVALUE);

    l2_fault = 0;
    asm volatile(
        "mov %%esp, %[ksave] \n\t"
        "mov $l2_fixed, %%esi \n\t"
        "push %[uds] \n\t"
        "push %[ustk] \n\t"
        "pushf \n\t"
        "push %[ucs] \n\t"
        "push $l2_do \n\t"
        "iret \n\t"
        "l2_do: \n\t"                        /* ring 3 */
        "push %%eax \n\t"
        "mov %[uds], %%eax \n\t"
        "mov %%ax, %%ds \n\t"
        "pop %%eax \n\t"
        "movl %[uval], (%[addr]) \n\t"       /* must fault */
        "l2_fixed: \n\t"
        "int $0x80 \n\t"
        "l2_done: \n\t"
        : [ksave]"=m"(l2_kernel_esp)
        : [addr]"r"(TEST_VADDR), [uval]"i"(UVALUE),
          [uds]"i"(USER_DS), [ucs]"i"(USER_CS),
          [ustk]"r"(l2_user_stack + sizeof l2_user_stack)
        : "eax", "esi", "memory");

    u32 final = *(volatile u32 *)TEST_VADDR;
    printf("ring-3 write: faulted=%d  page=%x (kernel wrote %x, ring-3 tried %x)\n",
           l2_fault, final, KVALUE, UVALUE);
    report("ring-3 write to RO user page faults despite WP=0 override",
           l2_fault == 1 && final == KVALUE);

    return report_summary();
}

/* #PF handler: skip the faulting write by returning to l2_fixed (in esi) */
asm(".pushsection .text \n"
    "l2_pf: \n\t"
    "add $4, %esp \n\t"
    "mov %esi, (%esp) \n\t"
    "movl $1, l2_fault \n\t"
    "iret \n\t"
    ".popsection \n");

/* int 0x80: return to ring 0 */
asm(".pushsection .text \n"
    "l2_kentry: \n\t"
    "mov l2_kernel_esp, %esp \n\t"
    "jmp l2_done \n\t"
    ".popsection \n");
