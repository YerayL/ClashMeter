//! Embed the Windows icon and manifest without requiring rc.exe or windres.
//! The linker accepts a regular COFF object with one .rsrc section. Layout:
//! https://learn.microsoft.com/windows/win32/debug/pe-format#the-rsrc-section
use std::{env, fs, path::PathBuf};

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity name="ClashMeter" type="win32" version="1.0.0.0" processorArchitecture="*"/>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls"
        version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2,PerMonitor</dpiAwareness>
    </windowsSettings>
  </application>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
</assembly>"#;

// Convert the ICO directory to GRPICONDIR. Each image's file offset becomes
// the 16-bit ID of a separate RT_ICON resource; the group itself is ID 1.
fn icons(ico: &[u8]) -> (Vec<Vec<u8>>, Vec<u8>) {
    assert_eq!(&ico[..4], &[0, 0, 1, 0], "expected a Windows ICO file");
    let count = u16::from_le_bytes([ico[4], ico[5]]);
    assert!(count > 0 && count <= 256, "invalid icon count");
    let mut images = Vec::new();
    let mut group = ico[..6].to_vec();
    for id in 1..=count {
        let at = 6 + 16 * (id as usize - 1);
        let entry = &ico[at..at + 16];
        let len = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
        let pos = u32::from_le_bytes(entry[12..].try_into().unwrap()) as usize;
        images.push(ico[pos..pos + len].to_vec());
        group.extend_from_slice(&entry[..12]);
        group.extend_from_slice(&id.to_le_bytes());
    }
    (images, group)
}

fn put32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn directory(buf: &mut Vec<u8>, count: usize) -> usize {
    let start = buf.len();
    buf.resize(start + 16 + count * 8, 0);
    buf[start + 14..start + 16].copy_from_slice(&(count as u16).to_le_bytes());
    start
}

fn child(buf: &mut Vec<u8>, entry: usize, id: u32, count: usize) -> usize {
    let start = directory(buf, count);
    put32(buf, entry, id);
    put32(buf, entry + 4, 0x8000_0000 | start as u32);
    start
}

fn resources() -> (Vec<u8>, Vec<u32>) {
    let (images, group) = icons(include_bytes!("icon.ico"));
    let kinds = [
        (3, images),
        (14, vec![group]),
        (24, vec![MANIFEST.as_bytes().to_vec()]),
    ];
    let mut buf = Vec::new();
    let root = directory(&mut buf, kinds.len());
    let mut leaves = Vec::new();
    // Directories use section-relative offsets: type -> ID -> neutral language.
    for (index, (kind, items)) in kinds.into_iter().enumerate() {
        let ids = child(&mut buf, root + 16 + 8 * index, kind, items.len());
        for (i, item) in items.into_iter().enumerate() {
            let lang = child(&mut buf, ids + 16 + 8 * i, i as u32 + 1, 1);
            leaves.push((lang + 16, item));
        }
    }
    let entries = buf.len();
    buf.resize(entries + leaves.len() * 16, 0);
    let mut relocations = Vec::new();
    for (i, (leaf, payload)) in leaves.into_iter().enumerate() {
        let entry = entries + 16 * i;
        put32(&mut buf, leaf + 4, entry as u32);
        let offset = buf.len() as u32;
        put32(&mut buf, entry, offset);
        put32(&mut buf, entry + 4, payload.len() as u32);
        // Only IMAGE_RESOURCE_DATA_ENTRY.OffsetToData needs a link-time RVA.
        relocations.push(entry as u32);
        buf.extend(payload);
        buf.resize((buf.len() + 3) & !3, 0);
    }
    (buf, relocations)
}

fn object(machine: u16, addr32nb: u16) -> Vec<u8> {
    let (data, relocations) = resources();
    let raw = 20 + 40; // COFF file header + one section header
    let reloc = raw + data.len();
    let symbols = reloc + 10 * relocations.len();
    let mut out = vec![0; raw];
    out[..2].copy_from_slice(&machine.to_le_bytes());
    out[2] = 1;
    put32(&mut out, 8, symbols as u32);
    put32(&mut out, 12, 1);
    out[20..28].copy_from_slice(b".rsrc\0\0\0");
    put32(&mut out, 36, data.len() as u32);
    put32(&mut out, 40, raw as u32);
    put32(&mut out, 44, reloc as u32);
    out[52..54].copy_from_slice(&(relocations.len() as u16).to_le_bytes());
    put32(&mut out, 56, 0x4030_0040); // read-only, four-byte aligned initialized data
    out.extend(data);
    for offset in relocations {
        out.extend(offset.to_le_bytes());
        out.extend(0u32.to_le_bytes()); // symbol index
        out.extend(addr32nb.to_le_bytes());
    }
    out.extend_from_slice(b".rsrc\0\0\0"); // static symbol at the start of section 1
    out.extend(0u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend([0, 0, 3, 0]);
    out.extend(4u32.to_le_bytes()); // empty COFF string table
    out
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=icon.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let (machine, kind) = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "x86_64" => (0x8664, 3),
        "x86" => (0x14c, 7),
        "aarch64" => (0xaa64, 2),
        arch => panic!("unsupported Windows architecture: {arch}"),
    };
    let path = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("clashmeter-resources.obj");
    fs::write(&path, object(machine, kind)).expect("writing Windows resources");
    println!("cargo:rustc-link-arg-bins={}", path.display());
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        // Do not let link.exe generate a second RT_MANIFEST entry.
        println!("cargo:rustc-link-arg-bins=/MANIFEST:NO");
    }
}
