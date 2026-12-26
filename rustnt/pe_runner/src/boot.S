    .section .text._start
    .align 4
    .code32
    .long 0x1BADB002
    .long 0x3
    .long 0xe4524ffb

    .globl _start
_start:
    cli
    cld
    mov $0x400000, %esp

    /* Zero pml4, pdpt, pd (3 * 4096 = 12288 bytes = 3072 dwords) */
    mov $pml4, %esi
    mov $3072, %ecx
    xor %eax, %eax
1:
    mov %eax, (%esi)
    add $4, %esi
    dec %ecx
    jne 1b

    /* Identity-map first 1 GiB using 512 * 2 MiB huge pages (P | W | PS = 0x83) */
    mov $pd, %esi
    xor %edi, %edi
1:
    mov %edi, %eax
    shl $21, %eax
    or $0x83, %eax
    mov %eax, (%esi)
    add $8, %esi
    inc %edi
    cmp $512, %edi
    jne 1b

    mov $pd, %eax
    or $0x3, %eax
    mov %eax, pdpt

    mov $pdpt, %eax
    or $0x3, %eax
    mov %eax, pml4

    /* Enable PAE */
    mov %cr4, %eax
    or $0x20, %eax
    mov %eax, %cr4

    /* Load PML4 */
    mov $pml4, %eax
    mov %eax, %cr3

    /* Enable Long Mode (IA32_EFER.LME) */
    mov $0xC0000080, %ecx
    rdmsr
    or $0x100, %eax
    wrmsr

    /* Enable paging + protected mode */
    mov %cr0, %eax
    or $0x80000001, %eax
    mov %eax, %cr0

    lgdt gdt64_ptr
    ljmp $0x08, $_start64

    .align 16
gdt64:
    .quad 0x0000000000000000
    .quad 0x00AF9A000000FFFF
    .quad 0x00AF92000000FFFF
gdt64_end:
gdt64_ptr:
    .word gdt64_end - gdt64 - 1
    .long gdt64

    .section .bss
    .align 4096
pml4:
    .space 4096
pdpt:
    .space 4096
pd:
    .space 4096
    .align 16
stack_bottom:
    .space 131072
stack_top:

    .text
    .code64
    .globl _start64
_start64:
    mov $0x10, %eax
    mov %eax, %ds
    mov %eax, %es
    mov %eax, %ss
    mov %eax, %fs
    mov %eax, %gs
    xor %rbp, %rbp
    mov $0x400000, %rsp
    mov $'B', %dil
    call serial_putc
    call main
1:
    hlt
    jmp 1b

    .globl serial_putc
serial_putc:
    mov $0x3F8, %dx
    mov %dil, %al
    outb %al, %dx
    ret

    .globl asm_ret42
asm_ret42:
    mov $42, %eax
    ret

    .globl verify_eax42
verify_eax42:
    cmp $42, %edi
    je 1f
    lea 32(%rsi), %eax
    jmp 2f
1:
    lea 16(%rsi), %eax
2:
    mov $0xF4, %dx
    outb %al, %dx
1:
    hlt
    jmp 1b

    /*
     * call_pe(entry: rdi, stack: rsi, mode: rdx) -> u64
     * Enters PE32+ code in 64-bit long mode with 16-byte aligned stack
     * and 32-byte Microsoft x64 ABI shadow space.
     */
    .globl call_pe
call_pe:
    push %rbx
    push %rbp
    mov %rsp, %rbp
    mov %rdx, %rbx
    test %rsi, %rsi
    jz 1f
    mov %rsi, %rsp
1:
    and $-16, %rsp
    sub $32, %rsp
    xor %rcx, %rcx
    xor %rdx, %rdx
    call *%rdi
    mov %rbp, %rsp
    cmp $42, %eax
    je 1f
    lea 32(%rbx), %eax
    jmp 2f
1:
    lea 16(%rbx), %eax
2:
    mov $0xF4, %dx
    outb %al, %dx
    pop %rbp
    pop %rbx
    ret

    /*
     * call_tls_cb(cb: rdi, dll_handle: rsi, reason: rdx, stack: rcx)
     * Calls a PE32+ TLS callback using Microsoft x64 ABI:
     *   rcx = DllHandle, rdx = Reason, r8 = Reserved (0)
     */
    .globl call_tls_cb
call_tls_cb:
    push %rbp
    mov %rsp, %rbp
    test %rcx, %rcx
    jz 1f
    mov %rcx, %rsp
1:
    and $-16, %rsp
    sub $32, %rsp
    mov %rsi, %rcx
    xor %r8, %r8
    call *%rdi
    mov %rbp, %rsp
    pop %rbp
    ret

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
