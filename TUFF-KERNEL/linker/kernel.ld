ENTRY(_start)

SECTIONS
{
    /* 1MB or higher for kernel */
    . = 1M;
    __kernel_start = .;

    .text :
    {
        __text_start = .;
        KEEP(*(.text.boot))
        *(.text .text.*)
        __text_end = .;
    }

    .rodata :
    {
        __rodata_start = .;
        *(.rodata .rodata.*)
        __rodata_end = .;
    }

    .data :
    {
        __data_start = .;
        *(.data .data.*)
        __data_end = .;
    }

    .bss :
    {
        __bss_start = .;
        *(.bss .bss.*)
        __bss_end = .;
    }
    __kernel_end = .;
}
