global _start

%include "header.inc"

    ; xchg where the register is also the address, across a page boundary to use the slow path
    mov eax, stack_top - 0x1000 - 2
    mov dword [eax], 0x12345678
    xchg eax, [eax]
    mov ebx, [stack_top - 0x1000 - 2]

    mov ecx, stack_top - 0x1000 - 1
    mov word [ecx], 0x9ABC
    xchg cx, [ecx]
    movzx edx, word [stack_top - 0x1000 - 1]

    mov esi, stack_top - 0x1000 - 3
    mov dword [esi], 0xCAFEBABE
    xchg [esi], esi
    mov edi, [stack_top - 0x1000 - 3]

%include "footer.inc"
