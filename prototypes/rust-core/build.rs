//! Generates the message types for both languages from messages.json, then compiles the C++ modules.
use std::{env, fmt::Write, fs, path::PathBuf};

fn fnv(text: &str) -> u64 {
    text.bytes()
        .fold(0xcbf29ce484222325, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

/// (rust type, C++ type, size, is_flat)
fn scalar(ty: &str) -> Option<(&'static str, &'static str, usize)> {
    Some(match ty {
        "u64" => ("u64", "std::uint64_t", 8),
        "i64" => ("i64", "std::int64_t", 8),
        "u32" => ("u32", "std::uint32_t", 4),
        "i32" => ("i32", "std::int32_t", 4),
        "f64" => ("f64", "double", 8),
        _ => return None,
    })
}

struct Out {
    rust: String,
    plain: String, // C++ structs, standard headers only
    wire: String,  // C++ glue that only the framework sees
}

fn flat(name: &str, fields: &[(String, String)], id: u64, o: &mut Out) {
    let (mut offset, mut align, mut checks_rs, mut checks_cpp) = (0, 1, String::new(), String::new());
    writeln!(
        o.rust,
        "#[repr(C)]\n#[derive(Clone, Copy, Debug, Default, PartialEq)]\npub struct {name} {{"
    )
    .unwrap();
    writeln!(o.plain, "struct {name} {{").unwrap();
    for (f, ty) in fields {
        let (rs, cpp, size) = scalar(ty).unwrap();
        offset = usize::div_ceil(offset, size) * size;
        align = align.max(size);
        writeln!(o.rust, "    pub {f}: {rs},").unwrap();
        writeln!(o.plain, "    {cpp} {f};").unwrap();
        writeln!(
            checks_rs,
            "const _: () = assert!(std::mem::offset_of!({name}, {f}) == {offset});"
        )
        .unwrap();
        writeln!(checks_cpp, "static_assert(offsetof({name}, {f}) == {offset});").unwrap();
        offset += size;
    }
    let size = usize::div_ceil(offset, align) * align;
    writeln!(
        o.rust,
        "}}\n{checks_rs}const _: () = assert!(size_of::<{name}>() == {size});"
    )
    .unwrap();
    writeln!(o.rust, "unsafe impl Message for {name} {{ const OPS: &'static TypeOps = &TypeOps::flat::<{name}>({id}, \"{name}\"); }}\n").unwrap();
    writeln!(o.plain, "}};\n").unwrap();
    writeln!(o.wire, "{checks_cpp}static_assert(sizeof({name}) == {size});").unwrap();
    writeln!(o.wire, "template <> struct tmrw::Wire<{name}> {{ static constexpr TypeOps ops = tmrw::flat_ops<{name}>({id}ULL, \"{name}\"); }};\n").unwrap();
}

/// A struct with strings or lists has a different layout in each language. Both sides can describe
/// theirs with the same `Raw` struct of pointers and lengths, and can build their own from it.
fn owning(name: &str, fields: &[(String, String)], id: u64, o: &mut Out) {
    let (mut rs, mut rs_raw, mut rs_ref, mut rs_view, mut rs_own, mut rs_borrow) = Default::default();
    let (mut cpp, mut cpp_view, mut cpp_raw, mut to_raw, mut own, mut borrow) = Default::default();
    fn w(s: &mut String, t: String) {
        s.push_str(&t);
        s.push('\n');
    }
    for (f, ty) in fields {
        let elem = ty.strip_prefix("vec<").and_then(|t| t.strip_suffix('>'));
        if let Some((r, c, _)) = scalar(ty) {
            for s in [&mut rs, &mut rs_raw, &mut rs_ref] {
                w(s, format!("    pub {f}: {r},"));
            }
            for s in [&mut cpp, &mut cpp_view, &mut cpp_raw] {
                w(s, format!("    {c} {f};"));
            }
            w(&mut rs_view, format!("            {f}: v.{f},"));
            w(&mut rs_own, format!("            {f}: raw.{f},"));
            w(&mut rs_borrow, format!("            {f}: raw.{f},"));
            w(&mut to_raw, format!("            .{f} = v.{f},"));
            w(&mut own, format!("            .{f} = raw.{f},"));
            w(&mut borrow, format!("            .{f} = raw.{f},"));
            continue;
        }
        w(&mut rs_raw, format!("    pub {f}: RawSlice,"));
        w(&mut cpp_raw, format!("    tmrw::RawSlice {f};"));
        w(
            &mut rs_view,
            format!(
                "            {f}: RawSlice::of(&v.{f}{}),",
                if ty == "string" { ".as_bytes()" } else { "" }
            ),
        );
        w(
            &mut to_raw,
            format!("            .{f} = {{v.{f}.data(), v.{f}.size()}},"),
        );
        if ty == "string" {
            w(&mut rs, format!("    pub {f}: String,"));
            w(&mut rs_ref, format!("    pub {f}: &'a str,"));
            w(
                &mut rs_own,
                format!("            {f}: unsafe {{ raw.{f}.str() }}?.to_owned(),"),
            );
            w(&mut rs_borrow, format!("            {f}: unsafe {{ raw.{f}.str() }}?,"));
            w(&mut cpp, format!("    std::string {f};"));
            w(&mut cpp_view, format!("    std::string_view {f};"));
            w(&mut own, format!("            .{f} = std::string{{raw.{f}.text()}},"));
            w(&mut borrow, format!("            .{f} = raw.{f}.text(),"));
        } else {
            let (r, c, _) = scalar(elem.expect("known type")).expect("lists hold scalars");
            w(&mut rs, format!("    pub {f}: Vec<{r}>,"));
            w(&mut rs_ref, format!("    pub {f}: &'a [{r}],"));
            w(
                &mut rs_own,
                format!("            {f}: unsafe {{ raw.{f}.slice::<{r}>() }}.to_vec(),"),
            );
            w(
                &mut rs_borrow,
                format!("            {f}: unsafe {{ raw.{f}.slice::<{r}>() }},"),
            );
            w(&mut cpp, format!("    std::vector<{c}> {f};"));
            w(&mut cpp_view, format!("    std::span<const {c}> {f};"));
            w(
                &mut own,
                format!("            .{f} = std::vector<{c}>(raw.{f}.as<{c}>(), raw.{f}.as<{c}>() + raw.{f}.len),"),
            );
            w(
                &mut borrow,
                format!("            .{f} = {{raw.{f}.as<{c}>(), raw.{f}.len}},"),
            );
        }
    }
    let (rust_repr, cpp_repr) = (fnv(&format!("rust:{id}")), fnv(&format!("cpp:{id}")));
    write!(o.rust, "#[derive(Clone, Debug, Default, PartialEq)]\npub struct {name} {{\n{rs}}}
#[repr(C)]\npub struct {name}Raw {{\n{rs_raw}}}
/// Reads a {name} in place, whichever language made it.
#[derive(Clone, Copy, Debug)]\npub struct {name}Ref<'a> {{\n{rs_ref}}}
const _: () = assert!(size_of::<{name}Raw>() <= MAX_RAW);
unsafe impl Message for {name} {{ const OPS: &'static TypeOps = &TypeOps::owning::<{name}>({id}, {rust_repr}, \"{name}\"); }}
unsafe impl Convert for {name} {{
    type Raw = {name}Raw;
    type Ref<'a> = {name}Ref<'a>;
    fn raw(v: &Self) -> Self::Raw {{\n        {name}Raw {{\n{rs_view}        }}\n    }}
    unsafe fn own(raw: &Self::Raw) -> Option<Self> {{\n        Some({name} {{\n{rs_own}        }})\n    }}
    unsafe fn borrow<'a>(raw: &Self::Raw) -> Option<{name}Ref<'a>> {{\n        Some({name}Ref {{\n{rs_borrow}        }})\n    }}
}}\n\n").unwrap();
    write!(o.plain, "struct {name} {{\n{cpp}}};\n
/// Reads a {name} in place, whichever language made it. Valid until process returns.\nstruct {name}View {{\n{cpp_view}}};\n\n").unwrap();
    write!(o.wire, "struct {name}Raw {{\n{cpp_raw}}};
template <> struct tmrw::Convert<{name}> {{
    using Raw = {name}Raw;
    static auto raw(const {name}& v) -> Raw {{\n        return {{\n{to_raw}        }};\n    }}
    static auto own(const Raw& raw) -> {name} {{\n        return {{\n{own}        }};\n    }}
}};
template <> struct tmrw::Wire<{name}> {{ static constexpr TypeOps ops = tmrw::owning_ops<{name}>({id}ULL, {cpp_repr}ULL, \"{name}\"); }};
template <> struct tmrw::ViewOf<{name}View> {{
    using Owner = {name};
    static auto borrow(const {name}Raw& raw) -> {name}View {{\n        return {{\n{borrow}        }};\n    }}
}};\n\n").unwrap();
}

fn generate(out: &PathBuf) {
    let json: serde_json::Value = serde_json::from_str(&fs::read_to_string("messages.json").unwrap()).unwrap();
    let mut o = Out {
        rust: String::new(),
        plain: "// Generated from messages.json. Standard headers only.\n#pragma once\n#include <cstdint>\n#include <span>\n#include <string>\n#include <string_view>\n#include <vector>\n\n".into(),
        wire: "// Generated from messages.json.\n#pragma once\n#include <cstddef>\n#include \"messages.hpp\"\n#include \"tmrw/types.hpp\"\n\n".into(),
    };
    for s in json["structs"].as_array().unwrap() {
        let name = s["name"].as_str().unwrap();
        let fields: Vec<(String, String)> = s["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| (f[0].as_str().unwrap().into(), f[1].as_str().unwrap().into()))
            .collect();
        let text = fields
            .iter()
            .map(|(f, t)| format!("{f}:{t}"))
            .collect::<Vec<_>>()
            .join(",");
        let id = fnv(&format!("{name}{{{text}}}"));
        if fields.iter().all(|(_, t)| scalar(t).is_some()) {
            flat(name, &fields, id, &mut o)
        } else {
            owning(name, &fields, id, &mut o)
        }
    }
    fs::write(out.join("messages.rs"), o.rust).unwrap();
    fs::write(out.join("messages.hpp"), o.plain).unwrap();
    fs::write(out.join("messages_wire.hpp"), o.wire).unwrap();
}

fn main() {
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    generate(&out);
    println!("cargo:rerun-if-changed=messages.json");
    println!("cargo:rerun-if-changed=cpp");
    for v in ["CXX", "TMRW_CXX_SANITIZE"] {
        println!("cargo:rerun-if-env-changed={v}");
    }

    let mut b = cc::Build::new();
    b.cpp(true)
        .std("c++26")
        .include("cpp")
        .include(&out)
        .include("third_party/glaze/include")
        .flag("-Wall")
        .flag("-Wextra")
        .flag_if_supported("-Wno-missing-field-initializers")
        .cargo_metadata(false);
    if env::var_os("CXX").is_none() {
        b.compiler("g++-14");
    }
    if env::var("PROFILE").unwrap() == "release" {
        b.opt_level(3);
    }
    if let Ok(s) = env::var("TMRW_CXX_SANITIZE") {
        b.flag(format!("-fsanitize={s}")).flag("-fno-omit-frame-pointer");
    }
    for f in fs::read_dir("cpp/modules").unwrap() {
        let p = f.unwrap().path();
        if p.extension().is_some_and(|e| e == "cpp") {
            b.file(p);
        }
    }
    b.compile("tmrw_cpp_modules");
    // Modules register themselves before main, so the linker must keep every object file.
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static:+whole-archive=tmrw_cpp_modules");
    println!("cargo:rustc-link-lib=stdc++");
}
