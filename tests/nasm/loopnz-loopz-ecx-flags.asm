global _start

%include "header.inc"

    mov ecx, 5
    cmp ecx, 5
    loopnz taken1
    or eax, 1
taken1:

    mov ecx, 1
    dec ecx
    loopnz taken2
    or eax, 2
taken2:

    mov ecx, 6
    cmp ecx, 5
    loopz taken3
    or eax, 4
taken3:

    mov ecx, 2
    test ecx, ecx
    loopz taken4
    or eax, 8
taken4:

    mov ecx, 5
    mov edx, 5
    cmp edx, ecx
    loopnz taken5
    or eax, 16
taken5:

    mov ecx, 0x10005
    cmp ecx, 0x10005
    db 67h
    loopnz taken6
    or eax, 32
taken6:

    mov ecx, 4
    sub ecx, 3
    loopnz taken7
    or eax, 64
taken7:

%include "footer.inc"
