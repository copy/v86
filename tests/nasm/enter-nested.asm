global _start

%include "header.inc"

    mov ebp, 0x11111111
    enter 8, 0
    mov dword [ebp-4], 0x22222222
    mov dword [ebp-8], 0x33333333

    enter 4, 1
    mov eax, [ebp]
    mov ebx, [ebp-4]

    enter 16, 3
    mov ecx, [ebp-4]
    mov edx, [ebp-8]
    mov esi, [ebp-12]

    db 66h
    enter 2, 2
    mov edi, [ebp-4]

%include "footer.inc"
