global _start

%include "header.inc"

    push -12345
    fild dword [esp]
    fxtract

%include "footer.inc"
