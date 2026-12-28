#include "libcflat.h"
#include "vm.h"
#include "processor.h"
#include "desc.h"
#include "asm/page.h"

/* A code frame is mapped at a user-accessible address and at a supervisor-only
 * alias. After ring 3 has run the code often enough for it to be compiled, a
 * ring-3 call to the alias must still #PF. */

#define ALIAS_VADDR 0xA0000000u
#define BLOB_RESULT 0x600Du
#define HEAT_ROUNDS 20000

extern tss32_t tss;
extern char l4_pf, l4_kentry, l4_blob, l4_blob_end;

volatile u32 l4_fault __attribute__((used));
volatile u32 l4_err __attribute__((used));
volatile u32 l4_ret __attribute__((used));
u32 l4_kernel_esp __attribute__((used));
u32 l4_user_esp __attribute__((used));
static unsigned char l4_user_stack[4096] __attribute__((aligned(16)));
static unsigned char l4_ring0_stack[4096] __attribute__((aligned(16)));

int main(void)
{
    setup_vm();

    unsigned long *cr3 = phys_to_virt(read_cr3());

    /* the identity mapping of the code frame is user-accessible */
    unsigned char *code = alloc_page();
    if (!code) { report("alloc_page failed", false); return report_summary(); }
    memcpy(code, &l4_blob, &l4_blob_end - &l4_blob);

    /* supervisor-only alias */
    install_page(cr3, virt_to_phys(code), (void *)ALIAS_VADDR);
    unsigned long *pte = get_pte(cr3, (void *)ALIAS_VADDR);
    *pte = virt_to_phys(code) | PT_PRESENT_MASK | PT_WRITABLE_MASK;
    invlpg((void *)ALIAS_VADDR);

    tss.ss0 = KERNEL_DS;
    tss.esp0 = (u32)(l4_ring0_stack + sizeof l4_ring0_stack);
    set_idt_entry(0x80, &l4_kentry, 3);
    set_idt_entry(14, &l4_pf, 0);

    /* leaves a tlb entry for the alias */
    report("supervisor reads the code through the alias",
           *(volatile unsigned char *)ALIAS_VADDR == *(volatile unsigned char *)code);

    l4_fault = 0;
    l4_err = 0;
    l4_ret = 0;
    l4_user_esp = (u32)(l4_user_stack + sizeof l4_user_stack);
    asm volatile(
        "mov %%esp, l4_kernel_esp \n\t"
        "mov $l4_fixed, %%esi \n\t"
        "push %[uds] \n\t"
        "push l4_user_esp \n\t"
        "pushf \n\t"
        "push %[ucs] \n\t"
        "push $l4_do \n\t"
        "iret \n\t"
        "l4_do: \n\t"                        /* ring 3 */
        "mov %[uds], %%eax \n\t"
        "mov %%ax, %%ds \n\t"
        "mov %[rounds], %%edi \n\t"
        "1: \n\t"
        "call *%%ebx \n\t"
        "dec %%edi \n\t"
        "jnz 1b \n\t"
        "xor %%eax, %%eax \n\t"
        "call *%%edx \n\t"                   /* must fault */
        "l4_fixed: \n\t"
        "mov %%eax, l4_ret \n\t"
        "int $0x80 \n\t"
        "l4_done: \n\t"
        :
        : "b"(code), "d"(ALIAS_VADDR), [rounds]"i"(HEAT_ROUNDS),
          [uds]"i"(USER_DS), [ucs]"i"(USER_CS)
        : "eax", "ecx", "esi", "edi", "memory");

    printf("ring-3 call to supervisor-only alias: faulted=%d error_code=%x eax=%x\n",
           l4_fault, l4_err, l4_ret);
    report("ring-3 fetch from supervisor-only alias of compiled code faults",
           l4_fault == 1 && l4_err == 5 && l4_ret != BLOB_RESULT);

    return report_summary();
}

/* position-independent, copied into the code frame */
asm(".pushsection .text \n"
    "l4_blob: \n\t"
    "mov $2000, %ecx \n\t"
    "1: \n\t"
    "dec %ecx \n\t"
    "jnz 1b \n\t"
    "mov $0x600D, %eax \n\t"
    "ret \n\t"
    "l4_blob_end: \n\t"
    ".popsection \n");

/* #PF handler: skip the faulting call by returning to l4_fixed (in esi) */
asm(".pushsection .text \n"
    "l4_pf: \n\t"
    "pop l4_err \n\t"
    "mov %esi, (%esp) \n\t"
    "movl $1, l4_fault \n\t"
    "iret \n\t"
    ".popsection \n");

/* int 0x80: return to ring 0 */
asm(".pushsection .text \n"
    "l4_kentry: \n\t"
    "mov l4_kernel_esp, %esp \n\t"
    "jmp l4_done \n\t"
    ".popsection \n");
