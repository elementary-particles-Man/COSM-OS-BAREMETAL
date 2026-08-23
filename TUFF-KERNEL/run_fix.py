import os

with open('src/kernel_runtime.rs', 'r') as f:
    content = f.read()

new_content = content.replace("loop {\n            unsafe { asm!(\"cli; hlt\", options(nomem, nostack)) }\n        }", "fatal_halt();")
new_content = new_content.replace("paging::init_paging(boot_info).expect(\"Failed to initialize NX paging\");", """if let Err(_) = paging::init_paging(boot_info) {
        serial_println!("TUFF-KERNEL: FATAL: Failed to initialize NX paging.");
        fatal_halt();
    }""")
new_content = new_content.replace("early_legacy::init_memory(boot_info);", """if let Err(_) = early_legacy::init_memory(boot_info) {
        serial_println!("TUFF-KERNEL: FATAL: Failed to initialize early memory.");
        fatal_halt();
    }""")

new_content = new_content.replace("pub fn enter(boot_info: &BootInfo) -> ! {", """fn fatal_halt() -> ! {
    loop {
        unsafe { asm!("cli; hlt", options(nomem, nostack)) }
    }
}

pub fn enter(boot_info: &BootInfo) -> ! {""")

with open('src/kernel_runtime.rs', 'w') as f:
    f.write(new_content)

with open('src/memory/early_legacy.rs', 'r') as f:
    mem_content = f.read()

mem_content = mem_content.replace("pub fn init_memory(boot_info: &BootInfo) {", "pub fn init_memory(boot_info: &BootInfo) -> Result<(), &'static str> {")
mem_content = mem_content.replace("return;", "return Ok(());")

if "Ok(())" not in mem_content:
    mem_content = mem_content + "\n    Ok(())\n"

with open('src/memory/early_legacy.rs', 'w') as f:
    f.write(mem_content)

with open('src/main.rs', 'r') as f:
    main_content = f.read()
main_content = main_content.replace("struct SleepFuture {\n    target_tick: u64,\n    registered: bool,\n}", "")
with open('src/main.rs', 'w') as f:
    f.write(main_content)

