use std::fs;
use std::io::Write;

fn main() {
    let out = std::env::var("OUT_DIR").unwrap();
    let mut linker = fs::File::create(format!("{out}/linker.ld")).unwrap();
    writeln!(
        linker,
        r#"
OUTPUT_FORMAT(elf64-x86-64)
ENTRY(_start)
SECTIONS {{
  . = 0x100000;
  .text.boot : {{
    *(.multiboot)
    *(.text._start)
  }}
  .text : {{
    *(.text)
    *(.text.*)
  }}
  .text.pe_image : {{
    *(.text.pe_image)
  }}
  .rodata : {{
    *(.rodata)
    *(.rodata.*)
  }}
  . = ALIGN(0x1000);
  .data : {{
    *(.data)
    *(.data.*)
    *(.got)
    *(.got.*)
  }}
  .bss : {{
    *(.bss)
    *(.bss.*)
    *(COMMON)
  }}
  /DISCARD/ : {{
    *(.eh_frame)
    *(.eh_frame_hdr)
    *(.note)
  }}
  _end = .;
}}
"#
    )
    .unwrap();
    println!("cargo:rustc-link-arg=-T{}", format!("{out}/linker.ld"));
    println!("cargo:rustc-link-arg=-nostdlib");
    println!("cargo:rustc-link-arg=-static");
    println!("cargo:rustc-link-arg=-znoexecstack");
    println!("cargo:rustc-link-arg=-no-pie");
    println!("cargo:rustc-link-arg=-zmax-page-size=4096");
    println!("cargo:rerun-if-changed=src/boot.S");
    cc::Build::new().flag("-m64").file("src/boot.S").compile("boot");
}
