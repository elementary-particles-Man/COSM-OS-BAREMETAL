ENTRY(_start)

PHDRS {
    text PT_LOAD FLAGS(5);
    rodata PT_LOAD FLAGS(4);
    data PT_LOAD FLAGS(6);
}

SECTIONS {
    . = 0x100000;
    __kernel_start = .;

    . = ALIGN(4096);
    __text_start = .;
    .text : {
        KEEP(*(.text.boot))
        *(.text .text.*)
    } :text
    __text_end = .;

    . = ALIGN(4096);
    __rodata_start = .;
    .rodata : {
        *(.rodata .rodata.*)
        *(.eh_frame .eh_frame.*)
    } :rodata
    __rodata_end = .;

    . = ALIGN(4096);
    __data_start = .;
    .data : {
        *(.data .data.*)
        *(.data.rel.ro .data.rel.ro.*)
        *(.got .got.*)
    } :data
    __data_end = .;

    . = ALIGN(4096);
    __bss_start = .;
    .bss (NOLOAD) : {
        *(.bss .bss.*)
        *(COMMON)
    } :data
    __bss_end = .;

    . = ALIGN(4096);
    __double_fault_stack_guard_bottom = .;
    .double_fault_stack_guard (NOLOAD) : {
        . += 0x1000;
    } :data
    __double_fault_stack_guard_top = .;
    __double_fault_stack_bottom = __double_fault_stack_guard_top;
    .double_fault_stack (NOLOAD) : {
        . += 0x5000;
    } :data
    __double_fault_stack_top = .;

    . = ALIGN(4096);
    __bootstrap_stack_guard_bottom = .;
    .bootstrap_stack_guard (NOLOAD) : {
        . += 0x1000;
    } :data
    __bootstrap_stack_guard_top = .;
    __bootstrap_stack_bottom = __bootstrap_stack_guard_top;
    .bootstrap_stack (NOLOAD) : {
        . += 0x10000;
    } :data
    __bootstrap_stack_top = .;

    . = ALIGN(4096);
    __runtime_stack_guard_bottom = .;
    .runtime_stack_guard (NOLOAD) : {
        . += 0x1000;
    } :data
    __runtime_stack_guard_top = .;
    __runtime_stack_bottom = __runtime_stack_guard_top;
    .runtime_stack (NOLOAD) : {
        . += 0x10000;
    } :data
    __runtime_stack_top = .;

    . = ALIGN(4096);
    __kernel_end = .;
}
