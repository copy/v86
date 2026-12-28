global _start

%include "header.inc"

    mov ecx, 3
    jmp check1
body1:
    inc eax
check1:
    cmp eax, 100
    loopnz body1

    mov ecx, 3
    jmp check2
body2:
    inc ebx
check2:
    test ebx, 0x40
    loopz body2

    mov ecx, 0x10003
    jmp check3
body3:
    inc edx
check3:
    cmp edx, 100
    db 67h
    loopnz body3

%include "footer.inc"
