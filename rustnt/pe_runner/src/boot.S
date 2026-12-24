    .section .text._start
    .align 4
    .long 0x1BADB002
    .long 3
    .long 0xe4524ffb
    .globl _start
_start:
    cli
    cld
    xor %rbp, %rbp
    mov $0x400000, %rsp
    mov $'B', %dil
    call serial_putc
    call main
    hlt
    jmp _start

    .section .bss
    .align 16
stack_bottom:
    .space 131072
stack_top:

    .text
    .globl serial_putc
serial_putc:
    mov $0x3F8, %dx
    mov %rdi, %rax
    outb %al, %dx
    ret

    .text
    .globl asm_ret42
asm_ret42:
    mov $42, %eax
    ret

    .text
    .globl verify_eax42
verify_eax42:
    cmp $42, %edi
    je .vpass
    lea 32(%rsi), %rax
    jmp .vexit
.vpass:
    lea 16(%rsi), %rax
.vexit:
    mov $0xF4, %dx
    outb %al, %dx
    hlt
    jmp .vexit

    .text
    .globl call_pe
call_pe:
    push %rbx
    mov %rdx, %rbx
    call *%rdi
    cmp $42, %eax
    je .cpass
    lea 32(%rbx), %rax
    jmp .cexit
.cpass:
    lea 16(%rbx), %rax
.cexit:
    mov $0xF4, %dx
    outb %al, %dx
    pop %rbx
    ret

    .text
    .globl asm_copy
asm_copy:
    cld
    xor %rcx, %rcx
1:
    cmp %rdx, %rcx
    jae 2f
    movzbl (%rsi,%rcx,1), %eax
    mov %al, (%rdi,%rcx,1)
    inc %rcx
    jmp 1b
2:
    ret

    .text
    .globl test_print
test_print:
    mov $'T', %dil
    call serial_putc
    mov $'E', %dil
    call serial_putc
    mov $'S', %dil
    call serial_putc
    mov $'T', %dil
    call serial_putc
    hlt
    jmp test_print
