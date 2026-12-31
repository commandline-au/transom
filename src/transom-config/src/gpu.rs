//! Graphics devices, and running a program on a particular one (hybrid
//! graphics, design 4.4). The desktop always runs on the GPU that drives
//! the screen; a program can be sent to the other one with PRIME render
//! offload: Mesa's DRI_PRIME and Vulkan device selection, or the NVIDIA
//! driver's own offload variables.

use std::fs;
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub struct Gpu {
    /// card0, card1 ...
    pub card: String,
    /// renderD128 ...
    pub render: Option<String>,
    /// PCI address, 0000:01:00.0
    pub pci: String,
    pub vendor: u16,
    pub device: u16,
    /// Kernel driver: i915, amdgpu, radeon, nouveau, nvidia, virtio-pci ...
    pub driver: String,
    /// The firmware's boot display: the integrated GPU on hybrid laptops.
    pub boot_vga: bool,
    /// Connected screens.
    pub screens: Vec<String>,
}

impl Gpu {
    pub fn vendor_name(&self) -> &'static str {
        match self.vendor {
            0x8086 => "Intel",
            0x1002 => "AMD",
            0x10de => "NVIDIA",
            0x1af4 => "virtual (virtio)",
            0x1234 => "virtual (QEMU)",
            0x15ad => "virtual (VMware)",
            0x80ee => "virtual (VirtualBox)",
            _ => "other",
        }
    }

    /// The environment that makes a program render on this GPU.
    pub fn offload_env(&self) -> Vec<(String, String)> {
        if self.driver == "nvidia" {
            return vec![
                ("__NV_PRIME_RENDER_OFFLOAD".into(), "1".into()),
                ("__GLX_VENDOR_LIBRARY_NAME".into(), "nvidia".into()),
                ("__VK_LAYER_NV_optimus".into(), "NVIDIA_only".into()),
            ];
        }
        vec![
            // Mesa's OpenGL: the device by PCI address (pci-0000_01_00_0).
            ("DRI_PRIME".into(), format!("pci-{}", self.pci.replace([':', '.'], "_"))),
            // Mesa's Vulkan device-select layer: vendor:device, and only that one.
            ("MESA_VK_DEVICE_SELECT".into(), format!("{:04x}:{:04x}!", self.vendor, self.device)),
        ]
    }
}

fn hex(p: &Path) -> u16 {
    fs::read_to_string(p).ok().and_then(|v| u16::from_str_radix(v.trim().trim_start_matches("0x"), 16).ok()).unwrap_or(0)
}

/// Every GPU with a display or render device, under `sys` (normally /sys).
pub fn list_in(sys: &Path) -> Vec<Gpu> {
    let drm = sys.join("class/drm");
    let Ok(entries) = fs::read_dir(&drm) else { return Vec::new() };
    let mut names: Vec<String> = entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    let mut gpus = Vec::new();
    for card in names.iter().filter(|n| n.starts_with("card") && !n.contains('-')) {
        let dev = drm.join(card).join("device");
        let pci = fs::read_link(&dev).ok().and_then(|l| l.file_name().map(|f| f.to_string_lossy().into_owned())).unwrap_or_default();
        let render = fs::read_dir(dev.join("drm")).ok().and_then(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).find(|n| n.starts_with("renderD")));
        let driver = fs::read_link(dev.join("driver")).ok().and_then(|l| l.file_name().map(|f| f.to_string_lossy().into_owned())).unwrap_or_default();
        let screens = names
            .iter()
            .filter(|n| n.starts_with(&format!("{card}-")))
            .filter(|n| fs::read_to_string(drm.join(n).join("status")).is_ok_and(|s| s.trim() == "connected"))
            .map(|n| n[card.len() + 1..].to_string())
            .collect();
        gpus.push(Gpu {
            card: card.clone(),
            render,
            pci,
            vendor: hex(&dev.join("vendor")),
            device: hex(&dev.join("device")),
            driver,
            boot_vga: fs::read_to_string(dev.join("boot_vga")).is_ok_and(|v| v.trim() == "1"),
            screens,
        });
    }
    gpus
}

pub fn list() -> Vec<Gpu> {
    list_in(Path::new("/sys"))
}

/// The GPU a program is sent to for "discrete": on a hybrid laptop the one
/// that isn't the boot display. None with a single GPU.
pub fn discrete(gpus: &[Gpu]) -> Option<&Gpu> {
    if gpus.len() < 2 {
        return None;
    }
    gpus.iter().find(|g| !g.boot_vga).or(gpus.get(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hybrid_laptop() {
        let root = std::env::temp_dir().join(format!("gpu-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let mk = |card: &str, pci: &str, vendor: &str, device: &str, boot: &str, conn: &[(&str, &str)]| {
            let dev = root.join("devices").join(pci);
            fs::create_dir_all(dev.join("drm").join(format!("renderD12{}", &card[4..]))).unwrap();
            fs::write(dev.join("vendor"), vendor).unwrap();
            fs::write(dev.join("device"), device).unwrap();
            fs::write(dev.join("boot_vga"), boot).unwrap();
            fs::create_dir_all(root.join("class/drm").join(card)).unwrap();
            std::os::unix::fs::symlink(&dev, root.join("class/drm").join(card).join("device")).unwrap();
            for (c, st) in conn {
                let d = root.join("class/drm").join(format!("{card}-{c}"));
                fs::create_dir_all(&d).unwrap();
                fs::write(d.join("status"), st).unwrap();
            }
        };
        mk("card0", "0000:00:02.0", "0x8086\n", "0x0416\n", "1\n", &[("eDP-1", "connected\n"), ("HDMI-A-1", "disconnected\n")]);
        mk("card1", "0000:01:00.0", "0x10de\n", "0x1391\n", "0\n", &[]);
        let gpus = list_in(&root);
        assert_eq!(gpus.len(), 2);
        assert_eq!((gpus[0].vendor_name(), gpus[0].screens.clone(), gpus[0].boot_vga), ("Intel", vec!["eDP-1".to_string()], true));
        let d = discrete(&gpus).unwrap();
        assert_eq!(d.card, "card1");
        let env = d.offload_env();
        assert_eq!(env[0], ("DRI_PRIME".to_string(), "pci-0000_01_00_0".to_string()));
        assert_eq!(env[1].1, "10de:1391!");
        assert!(discrete(&gpus[..1]).is_none());
        let _ = fs::remove_dir_all(root);
    }
}
