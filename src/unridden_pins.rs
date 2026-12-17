use serde::{Deserialize, Serialize};

pub const LINUX_X64: &str = "linux-x64";
pub const MACOS_ARM64: &str = "macos-arm64";

const UNRIDDEN_VERSION: &str = "0.4.0";
const UNRIDDEN_COMMIT: &str = "48ec3a9bf5906b44e51fba3bbf663bafaebd1e2a";
const WORKER_LICENSE: &str = "Apache-2.0 (Unridden), with llama.cpp (MIT)";
const CUDA_WORKER_LICENSE: &str =
    "Apache-2.0 (Unridden), with llama.cpp (MIT) and NVIDIA CUDA runtime libraries (NVIDIA CUDA EULA)";
const MACOS_REFUSED: &str = "Unridden publishes no macOS arm64 worker bundle yet (potto007/unridden#49), so inspan \
                             cannot install local board decisions on this Mac. Nothing was downloaded, and no hosted \
                             model is used in its place.";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Artifact {
    pub id: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
    pub license: String,
}

impl Artifact {
    fn new(id: &str, url: &str, size: u64, sha256: &str, license: &str) -> Artifact {
        Artifact { id: id.into(), url: url.into(), size, sha256: sha256.into(), license: license.into() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Flavor {
    Cpu,
    Cuda12,
    Cuda13,
}

impl Flavor {
    pub fn as_str(self) -> &'static str {
        match self {
            Flavor::Cpu => "cpu",
            Flavor::Cuda12 => "cuda12",
            Flavor::Cuda13 => "cuda13",
        }
    }

    /// The CUDA flavor an NVIDIA driver can run, from NVIDIA's minimum-driver table, as Unridden's own fetch picks it.
    pub fn for_driver(driver: Option<(u32, u32)>) -> Flavor {
        match driver {
            Some(d) if d >= (580, 65) => Flavor::Cuda13,
            Some(d) if d >= (525, 60) => Flavor::Cuda12,
            _ => Flavor::Cpu,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Worker {
    pub platform: String,
    pub flavor: Flavor,
    pub artifact: Artifact,
}

#[derive(Clone, Debug)]
pub struct Runtime {
    pub version: String,
    pub commit: String,
    pub python: String,
    pub glibc: Option<(u32, u32)>,
    pub cuda_archs: Vec<(u32, u32)>,
    pub source: Artifact,
    pub uv: Vec<(String, Artifact)>,
    pub workers: Vec<Worker>,
}

impl Runtime {
    pub fn uv(&self, platform: &str) -> Option<&Artifact> {
        self.uv.iter().find(|(p, _)| p == platform).map(|(_, a)| a)
    }

    pub fn worker(&self, platform: &str, flavor: Flavor) -> Option<&Artifact> {
        self.workers.iter().find(|w| w.platform == platform && w.flavor == flavor).map(|w| &w.artifact)
    }

    pub fn publishes(&self, platform: &str) -> bool {
        self.uv(platform).is_some() && self.workers.iter().any(|w| w.platform == platform)
    }
}

#[derive(Clone, Debug)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub file: String,
    pub hardware: String,
    pub artifact: Artifact,
}

#[derive(Clone, Debug)]
pub struct Manifest {
    pub runtime: Runtime,
    pub models: Vec<Model>,
    pub refused: Vec<(String, String)>,
}

impl Manifest {
    pub fn model(&self, id: &str) -> Option<&Model> {
        self.models.iter().find(|m| m.id == id)
    }

    pub fn pinned() -> Manifest {
        let release = format!("https://github.com/potto007/unridden/releases/download/v{UNRIDDEN_VERSION}");
        let worker = |flavor: Flavor, size: u64, sha256: &str| {
            let name = format!("unridden-worker-{UNRIDDEN_VERSION}-{LINUX_X64}-{}.tar.gz", flavor.as_str());
            let license = if flavor == Flavor::Cpu { WORKER_LICENSE } else { CUDA_WORKER_LICENSE };
            Worker {
                platform: LINUX_X64.into(),
                flavor,
                artifact: Artifact::new(
                    &format!("worker-{}", flavor.as_str()),
                    &format!("{release}/{name}"),
                    size,
                    sha256,
                    license,
                ),
            }
        };
        let gguf =
            |repo: &str, revision: &str, file: &str| format!("https://huggingface.co/{repo}/resolve/{revision}/{file}");
        Manifest {
            runtime: Runtime {
                version: UNRIDDEN_VERSION.into(),
                commit: UNRIDDEN_COMMIT.into(),
                python: "3.12".into(),
                glibc: Some((2, 39)),
                cuda_archs: vec![(8, 0), (8, 6), (8, 9), (9, 0), (12, 0)],
                source: Artifact::new(
                    "source",
                    &format!("https://codeload.github.com/potto007/unridden/tar.gz/{UNRIDDEN_COMMIT}"),
                    2_296_949,
                    "d5c155137c9b68264c51c36d5e1499d578798ea68a8951037ba3b7820a7ff6f4",
                    "Apache-2.0",
                ),
                uv: vec![(
                    LINUX_X64.into(),
                    Artifact::new(
                        "uv",
                        "https://github.com/astral-sh/uv/releases/download/0.13.13/uv-x86_64-unknown-linux-gnu.tar.gz",
                        17_316_400,
                        "f5721ccf97321af0b405ca7d615a830a332848e3dfb293bcd93e95c829ab37a9",
                        "MIT OR Apache-2.0",
                    ),
                )],
                workers: vec![
                    worker(Flavor::Cpu, 4_520_169, "29e29121f7e556f0e69587d91b89a7a653b0e682af35e75307bd39b21ce42193"),
                    worker(
                        Flavor::Cuda12,
                        786_443_273,
                        "1fb794db5a2a45ee691909a50c07fb51bc65482e941111bb2926570497d6fd51",
                    ),
                    worker(
                        Flavor::Cuda13,
                        631_324_285,
                        "bffd97d6fa6f2f14fa014417460439547bed250921f00d80fef0e4f0a10e60a8",
                    ),
                ],
            },
            models: vec![
                Model {
                    id: "e4b".into(),
                    name: "Gemma 4 E4B".into(),
                    file: "gemma-4-E4B-it-UD-Q4_K_XL.gguf".into(),
                    hardware: "The smaller, faster option. Runs on an NVIDIA GPU or, slowly, on the CPU; Unridden has \
                               not qualified a minimum GPU memory size."
                        .into(),
                    artifact: Artifact::new(
                        "model-e4b",
                        &gguf(
                            "unsloth/gemma-4-E4B-it-GGUF",
                            "bfc15c382204943c3a8fff0c750b94ae2364d7a3",
                            "gemma-4-E4B-it-UD-Q4_K_XL.gguf",
                        ),
                        5_126_306_944,
                        "3cf61de12daa015ee0f7b68e7b7c541405bf220e1e942bad8b47cab827d7df80",
                        "Apache-2.0",
                    ),
                },
                Model {
                    id: "26b-a4b".into(),
                    name: "Gemma 4 26B-A4B".into(),
                    file: "gemma-4-26B-A4B-it-UD-Q4_K_XL.gguf".into(),
                    hardware: "The more accurate option. Needs about 18 GiB of free GPU memory at the default \
                               2048-token context, or runs slowly on the CPU."
                        .into(),
                    artifact: Artifact::new(
                        "model-26b-a4b",
                        &gguf(
                            "unsloth/gemma-4-26B-A4B-it-GGUF",
                            "c099eb48e663fd284577b04978a94ffccb261841",
                            "gemma-4-26B-A4B-it-UD-Q4_K_XL.gguf",
                        ),
                        17_010_980_576,
                        "ef728c8e0c337fd1067b947af006e38a9ef2419e56feced4fd29b4bf0636e30c",
                        "Apache-2.0",
                    ),
                },
            ],
            refused: vec![(MACOS_ARM64.into(), MACOS_REFUSED.into())],
        }
    }
}

pub fn host_platform() -> String {
    let os = std::env::consts::OS;
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    };
    format!("{os}-{arch}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pin_is_https_with_a_sha256_and_a_license() {
        let m = Manifest::pinned();
        let mut all: Vec<&Artifact> = vec![&m.runtime.source];
        all.extend(m.runtime.uv.iter().map(|(_, a)| a));
        all.extend(m.runtime.workers.iter().map(|w| &w.artifact));
        all.extend(m.models.iter().map(|m| &m.artifact));
        for a in all {
            assert!(a.url.starts_with("https://"), "{}", a.id);
            assert!(a.sha256.len() == 64 && a.sha256.bytes().all(|b| b.is_ascii_hexdigit()), "{}", a.id);
            assert!(a.size > 0 && !a.license.is_empty(), "{}", a.id);
        }
        assert!(m.runtime.publishes(LINUX_X64));
        assert!(!m.runtime.publishes(MACOS_ARM64));
    }

    #[test]
    fn the_driver_picks_the_newest_cuda_it_runs() {
        assert_eq!(Flavor::for_driver(None), Flavor::Cpu);
        assert_eq!(Flavor::for_driver(Some((470, 1))), Flavor::Cpu);
        assert_eq!(Flavor::for_driver(Some((525, 60))), Flavor::Cuda12);
        assert_eq!(Flavor::for_driver(Some((580, 64))), Flavor::Cuda12);
        assert_eq!(Flavor::for_driver(Some((580, 65))), Flavor::Cuda13);
    }
}
