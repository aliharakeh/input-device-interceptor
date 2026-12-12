//! The GPUs Windows reports (DXGI), for the "Graphics card" setting.

/// Names of the hardware adapters, in DXGI order (the first drives the primary display), without duplicates.
#[cfg(windows)]
pub fn adapter_names() -> Vec<String> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1};

    let mut out: Vec<String> = Vec::new();
    // SAFETY: creates a DXGI factory and reads adapter descriptions; no pointers outlive the calls.
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return out;
    };
    let mut i = 0;
    // SAFETY: EnumAdapters1 fails (DXGI_ERROR_NOT_FOUND) past the last adapter, which ends the loop.
    while let Ok(adapter) = unsafe { factory.EnumAdapters1(i) } {
        i += 1;
        // SAFETY: GetDesc1 on a valid adapter.
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };
        if desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0 {
            continue;
        }
        let len = desc
            .Description
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(desc.Description.len());
        let name = String::from_utf16_lossy(&desc.Description[..len]).trim().to_owned();
        if !name.is_empty() && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

#[cfg(not(windows))]
pub fn adapter_names() -> Vec<String> {
    Vec::new()
}
