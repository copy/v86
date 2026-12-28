#include "libcflat.h"
#include "vm.h"
#include "processor.h"
#include "asm/page.h"

/* A code frame is mapped at two virtual addresses, and the code jumps with a
 * conditional jump from the first mapping to its own fallthrough address in the
 * second. After the code has been compiled, the second
 * mapping is changed to a different frame; the jump must then reach the new
 * frame. */

#define VADDR1 0xA0000000u
#define VADDR2 0xA0400000u
#define HEAT_ROUNDS 20000
#define OTHER_RESULT 0x600Du

extern char blob, blob_target, blob_ip, blob_end, other_target, other_end;

int main(void)
{
    setup_vm();

    unsigned long *cr3 = phys_to_virt(read_cr3());

    unsigned char *code = alloc_page();
    unsigned char *other = alloc_page();
    if (!code || !other) { report("alloc_page failed", false); return report_summary(); }
    memcpy(code, &blob, &blob_end - &blob);
    memset(other, 0xCC, PAGE_SIZE);
    memcpy(other + (&blob_target - &blob), &other_target, &other_end - &other_target);

    install_page(cr3, virt_to_phys(code), (void *)VADDR1);
    install_page(cr3, virt_to_phys(code), (void *)VADDR2);

    u32 (*fn)(void) = (void *)VADDR1;
    u32 expected_ip = VADDR2 + (&blob_ip - &blob);

    u32 result = 0;
    for (int i = 0; i < HEAT_ROUNDS; i++)
        result = fn();
    printf("ip after jump into second mapping: %x (expected %x)\n", result, expected_ip);
    report("jump into second mapping of the same frame has correct ip", result == expected_ip);

    install_page(cr3, virt_to_phys(other), (void *)VADDR2);
    invlpg((void *)VADDR2);

    result = fn();
    printf("after remapping the second mapping: %x (expected %x)\n", result, OTHER_RESULT);
    report("jump into second mapping reaches the new frame", result == OTHER_RESULT);

    return report_summary();
}

/* copied into the code frame; jumps from VADDR1 to the same offset in VADDR2
 * and returns the address it is running at */
asm(".pushsection .text \n"
    "blob: \n\t"
    "mov $2000, %ecx \n\t"
    "1: \n\t"
    "dec %ecx \n\t"
    "jnz 1b \n\t"
    ".byte 0x0F, 0x84 \n\t"
    ".long 0x400000 + blob_target - 2f \n\t"
    "2: \n\t"
    "blob_target: \n\t"
    "call blob_ip \n\t"
    "blob_ip: \n\t"
    "pop %eax \n\t"
    "ret \n\t"
    "blob_end: \n\t"
    "other_target: \n\t"
    "mov $0x600D, %eax \n\t"
    "ret \n\t"
    "other_end: \n\t"
    ".popsection \n");
