use backsplice_core::RuntimeKind;

pub fn demangle_symbol(raw: &str) -> String {
    let trimmed = raw.strip_prefix('_').unwrap_or(raw);
    if raw.starts_with("_ZN") || raw.starts_with("_R") || trimmed.starts_with("_R") {
        let d = rustc_demangle::demangle(raw).to_string();
        if d != raw {
            return d;
        }
        let d2 = rustc_demangle::demangle(trimmed).to_string();
        if d2 != trimmed {
            return d2;
        }
    }
    raw.to_string()
}

pub fn classify_runtime(symbol: &str, module_path: &str, file: &str) -> RuntimeKind {
    let sym_l = symbol.to_ascii_lowercase();
    let mod_l = module_path.to_ascii_lowercase();
    let file_l = file.to_ascii_lowercase();

    if sym_l.contains("arrow_array")
        || sym_l.contains("arrow_schema")
        || sym_l.contains("arrowarray")
        || sym_l.contains("pycapsule")
        || sym_l.contains("__arrow_c_")
        || sym_l.contains("pyo3_arrow")
    {
        return RuntimeKind::ArrowCapsule;
    }
    if sym_l.contains("nanobind")
        || sym_l.contains("nb_")
        || sym_l.contains("pybind11")
        || mod_l.contains("nanobind")
        || file_l.contains("nanobind")
        || file_l.contains("pybind11")
    {
        return RuntimeKind::Nanobind;
    }
    if sym_l.contains("pyo3")
        || sym_l.contains("__pyfunction_")
        || sym_l.contains("py_method")
        || sym_l.contains("trampoline")
        || file_l.ends_with(".rs")
    {
        return RuntimeKind::RustPyo3;
    }
    if sym_l.contains("_pyeval_")
        || sym_l.contains("pyeval_")
        || sym_l.contains("_pyobject_vectorcall")
        || sym_l.contains("pyfunction_call")
        || mod_l.contains("libpython3.")
        || mod_l.contains("python3.")
        || file_l.ends_with(".py")
    {
        return RuntimeKind::Python;
    }
    if file_l.ends_with(".c")
        || file_l.ends_with(".cc")
        || file_l.ends_with(".cpp")
        || file_l.ends_with(".cxx")
        || file_l.ends_with(".h")
        || file_l.ends_with(".hpp")
        || sym_l.starts_with("_z")
    {
        return RuntimeKind::CCpp;
    }
    RuntimeKind::Unknown
}

pub fn x86_64_reg_name(reg_num: u16) -> Option<&'static str> {
    match reg_num {
        0 => Some("rax"),
        1 => Some("rdx"),
        2 => Some("rcx"),
        3 => Some("rbx"),
        4 => Some("rsi"),
        5 => Some("rdi"),
        6 => Some("rbp"),
        7 => Some("rsp"),
        8 => Some("r8"),
        9 => Some("r9"),
        10 => Some("r10"),
        11 => Some("r11"),
        12 => Some("r12"),
        13 => Some("r13"),
        14 => Some("r14"),
        15 => Some("r15"),
        16 => Some("rip"),
        _ => None,
    }
}

pub fn lookup_reg_value(
    regs: &std::collections::BTreeMap<String, u64>,
    reg_num: u16,
) -> Option<u64> {
    if let Some(name) = x86_64_reg_name(reg_num)
        && let Some(&val) = regs.get(name)
    {
        return Some(val);
    }
    let key = format!("r{reg_num}");
    regs.get(&key).copied()
}
