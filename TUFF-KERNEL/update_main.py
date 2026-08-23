import re

with open("src/main.rs", "r") as f:
    content = f.read()

# Replace the memory map buffer and exit_boot_services code
new_code = """
    const MAX_DESCRIPTORS: usize = 1024;
    static mut BOOT_MEMORY_MAP: [core::mem::MaybeUninit<uefi::table::boot::MemoryDescriptor>; MAX_DESCRIPTORS] =
        [core::mem::MaybeUninit::uninit(); MAX_DESCRIPTORS];

    serial_println!("TUFF-BOOT: Attempting to exit UEFI Boot Services...");
    let (_runtime_system_table, mmap) = system_table.exit_boot_services();
    serial_println!("TUFF-BOOT: Successfully exited UEFI Boot Services.");
    
    let mut count = 0;
    for desc in mmap.entries() {
        if count >= MAX_DESCRIPTORS {
            serial_println!("TUFF-BOOT: FATAL: Memory map exceeds maximum descriptor capacity of {}.", MAX_DESCRIPTORS);
            loop {
                unsafe { core::arch::asm!("cli; hlt"); }
            }
        }
        unsafe {
            BOOT_MEMORY_MAP[count].write(*desc);
        }
        count += 1;
    }
    
    _k_boot_info.memory_map_addr = unsafe { BOOT_MEMORY_MAP.as_ptr() as u64 };
    _k_boot_info.memory_map_entry_count = count as u64;
    _k_boot_info.memory_map_captured = true;
    _k_boot_info.boot_services_exited = true;
    
    serial_println!(
        "TUFF-BOOT: Final memory map captured ({} descriptors copied to static buffer)",
        count
    );

    x86_64::instructions::interrupts::disable();

    crate::kernel_runtime::enter(&_k_boot_info);
}
"""

start_str = "    static mut BOOT_MEMORY_MAP_BUF"
end_str = "crate::kernel_runtime::enter(&_k_boot_info);\n}"

idx_start = content.find(start_str)
idx_end = content.find(end_str) + len(end_str)

new_content = content[:idx_start] + new_code + content[idx_end:]

with open("src/main.rs", "w") as f:
    f.write(new_content)
