import os

with open('src/memory/early_legacy.rs', 'r') as f:
    content = f.read()

content = content.replace('return Ok(());', 'return Err("Memory error");')

# Wait, I want Ok(()) at the end of init_memory only!
# So let's restore it manually.
