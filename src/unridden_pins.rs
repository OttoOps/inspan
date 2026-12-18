use serde::{Deserialize, Serialize};

pub const LINUX_X64: &str = "linux-x64";
pub const MACOS_ARM64: &str = "macos-arm64";
pub const MACOS_X64: &str = "macos-x64";
pub const GIB: u64 = 1 << 30;
pub const GEMMA_API_MODEL: &str = "local-gemma-unridden-v1";

const UNRIDDEN_VERSION: &str = "0.5.0";
const UNRIDDEN_COMMIT: &str = "ecfe1a4234a0e82640fcda2254dd74ebbf1223a3";
const UV_RELEASE: &str = "https://github.com/astral-sh/uv/releases/download/0.13.13";
const WORKER_LICENSE: &str = "Apache-2.0 (Unridden), with llama.cpp (MIT)";
const CUDA_WORKER_LICENSE: &str =
    "Apache-2.0 (Unridden), with llama.cpp (MIT) and NVIDIA CUDA runtime libraries (NVIDIA CUDA EULA)";
const INTEL_MAC_REFUSED: &str = "Unridden publishes its macOS worker for Apple Silicon (macos-arm64) only, so inspan \
                                 cannot install local board decisions on an Intel Mac. On an Apple Silicon Mac this \
                                 means inspan itself runs under Rosetta: install the aarch64-apple-darwin build of \
                                 inspan, then reopen Settings. Nothing was downloaded, and no hosted model is used in \
                                 its place.";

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
    Metal,
}

impl Flavor {
    pub fn as_str(self) -> &'static str {
        match self {
            Flavor::Cpu => "cpu",
            Flavor::Cuda12 => "cuda12",
            Flavor::Cuda13 => "cuda13",
            Flavor::Metal => "metal",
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
    pub macos: Option<(u32, u32)>,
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

/// A file a model needs beside its primary GGUF, which the worker takes with `--shard` and keeps in host memory.
#[derive(Clone, Debug)]
pub struct Shard {
    pub file: String,
    pub artifact: Artifact,
}

#[derive(Clone, Debug)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub api_model: String,
    pub file: String,
    pub hardware: String,
    pub metal_hardware: String,
    pub metal_memory: u64,
    pub artifact: Artifact,
    pub shards: Vec<Shard>,
}

impl Model {
    pub fn hardware(&self, platform: &str) -> &str {
        if platform == MACOS_ARM64 { &self.metal_hardware } else { &self.hardware }
    }

    /// The primary GGUF, then each shard, as the file name each one is pinned under.
    pub fn files(&self) -> impl Iterator<Item = (&str, &Artifact)> {
        std::iter::once((self.file.as_str(), &self.artifact))
            .chain(self.shards.iter().map(|s| (s.file.as_str(), &s.artifact)))
    }

    pub fn size(&self) -> u64 {
        self.files().map(|(_, a)| a.size).sum()
    }

    pub fn shard_bytes(&self) -> u64 {
        self.shards.iter().map(|s| s.artifact.size).sum()
    }

    /// The memory to leave free for this model on `platform`, where it is known: on Apple Silicon, what Unridden
    /// measured with the GPU at the default 2048-token context plus the shards, which share the same unified memory;
    /// elsewhere the shards alone, which the worker keeps in host memory whichever device runs the rest.
    pub fn memory(&self, platform: &str) -> Option<u64> {
        let shards = self.shard_bytes();
        if platform == MACOS_ARM64 {
            Some(self.metal_memory.saturating_add(shards))
        } else {
            (shards > 0).then_some(shards)
        }
    }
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
        let worker = |platform: &str, flavor: Flavor, size: u64, sha256: &str| {
            let name = format!("unridden-worker-{UNRIDDEN_VERSION}-{platform}-{}.tar.gz", flavor.as_str());
            let cuda = matches!(flavor, Flavor::Cuda12 | Flavor::Cuda13);
            let license = if cuda { CUDA_WORKER_LICENSE } else { WORKER_LICENSE };
            Worker {
                platform: platform.into(),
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
                macos: Some((14, 0)),
                cuda_archs: vec![(8, 0), (8, 6), (8, 9), (9, 0), (12, 0)],
                source: Artifact::new(
                    "source",
                    &format!("https://codeload.github.com/potto007/unridden/tar.gz/{UNRIDDEN_COMMIT}"),
                    2_314_957,
                    "7f61d40b82d7ac422179c8a43964648f9bb8704d8c773ae2aee2e552f6b831b1",
                    "Apache-2.0",
                ),
                uv: vec![
                    (
                        LINUX_X64.into(),
                        Artifact::new(
                            "uv",
                            &format!("{UV_RELEASE}/uv-x86_64-unknown-linux-gnu.tar.gz"),
                            17_316_400,
                            "f5721ccf97321af0b405ca7d615a830a332848e3dfb293bcd93e95c829ab37a9",
                            "MIT OR Apache-2.0",
                        ),
                    ),
                    (
                        MACOS_ARM64.into(),
                        Artifact::new(
                            "uv",
                            &format!("{UV_RELEASE}/uv-aarch64-apple-darwin.tar.gz"),
                            14_775_736,
                            "9e859ab62a9ad9a37ad8f33bb6982fd1529f1d6cd166355b77eb30fec703a5e5",
                            "MIT OR Apache-2.0",
                        ),
                    ),
                ],
                workers: vec![
                    worker(
                        LINUX_X64,
                        Flavor::Cpu,
                        4_547_998,
                        "e81693d0a1cff20b10fe75d727c0b8f57a48dc8b9af53875625fdf433f642c75",
                    ),
                    worker(
                        LINUX_X64,
                        Flavor::Cuda12,
                        787_268_460,
                        "b208c00bfd1cd653207ef482697a09d953f161e4738ee607fe78af99edbdd458",
                    ),
                    worker(
                        LINUX_X64,
                        Flavor::Cuda13,
                        632_138_741,
                        "3338d6b7a8c5db8b82a9cc957e45539fc30b0e6f1cd2e620cbe69b89319ffdb1",
                    ),
                    worker(
                        MACOS_ARM64,
                        Flavor::Metal,
                        3_848_346,
                        "ed5a224f8988000781dfe55309e1c9d92ff96d5fb3c4555bde1865574fefb684",
                    ),
                ],
            },
            models: vec![
                Model {
                    id: "e4b".into(),
                    name: "Gemma 4 E4B".into(),
                    api_model: GEMMA_API_MODEL.into(),
                    file: "gemma-4-E4B-it-UD-Q4_K_XL.gguf".into(),
                    hardware: "The smaller, faster option. Runs on an NVIDIA GPU or, slowly, on the CPU; Unridden has \
                               not qualified a minimum GPU memory size."
                        .into(),
                    metal_hardware: "The smaller, faster option. Runs on the Apple GPU through Metal.".into(),
                    metal_memory: 6 * GIB,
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
                    shards: Vec::new(),
                },
                Model {
                    id: "26b-a4b".into(),
                    name: "Gemma 4 26B-A4B".into(),
                    api_model: GEMMA_API_MODEL.into(),
                    file: "gemma-4-26B-A4B-it-UD-Q4_K_XL.gguf".into(),
                    hardware: "The more accurate option. Needs about 18 GiB of free GPU memory at the default \
                               2048-token context, or runs slowly on the CPU."
                        .into(),
                    metal_hardware: "The more accurate option. Runs on the Apple GPU through Metal.".into(),
                    metal_memory: 18 * GIB,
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
                    shards: Vec::new(),
                },
            ],
            refused: vec![(MACOS_X64.into(), INTEL_MAC_REFUSED.into())],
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
        all.extend(m.models.iter().flat_map(|m| m.files().map(|(_, a)| a)));
        for a in all {
            assert!(a.url.starts_with("https://"), "{}", a.id);
            assert!(a.sha256.len() == 64 && a.sha256.bytes().all(|b| b.is_ascii_hexdigit()), "{}", a.id);
            assert!(a.size > 0 && !a.license.is_empty(), "{}", a.id);
        }
        assert!(m.runtime.publishes(LINUX_X64));
        assert!(m.runtime.publishes(MACOS_ARM64));
        assert!(!m.runtime.publishes(MACOS_X64));
        assert!(m.refused.iter().any(|(p, why)| p == MACOS_X64 && why.contains("Rosetta")));
        for model in &m.models {
            assert!(!model.api_model.is_empty(), "{}", model.id);
            let names: std::collections::BTreeSet<&str> = model.files().map(|(f, _)| f).collect();
            assert_eq!(names.len(), model.shards.len() + 1, "{}: every file has its own name", model.id);
            assert!(model.shards.len() <= 1, "{}: Unridden's serve takes one --shard", model.id);
        }
    }

    #[test]
    fn shards_count_toward_the_size_and_the_host_memory() {
        let mut m = Manifest::pinned().models[0].clone();
        assert_eq!((m.size(), m.memory(LINUX_X64)), (m.artifact.size, None));
        assert_eq!(m.memory(MACOS_ARM64), Some(6 * GIB));
        let engram =
            Artifact::new("model-e4b-engram", "https://example.test/e.gguf_file", 3 * GIB, &"a".repeat(64), "x");
        m.shards.push(Shard { file: "e.gguf_file".into(), artifact: engram });
        assert_eq!(m.size(), m.artifact.size + 3 * GIB);
        assert_eq!(m.memory(LINUX_X64), Some(3 * GIB), "the shard stays in host memory beside a CUDA GPU");
        assert_eq!(m.memory(MACOS_ARM64), Some(9 * GIB), "unified memory holds the GPU part and the shard");
        let files: Vec<&str> = m.files().map(|(f, _)| f).collect();
        assert_eq!(files, [m.file.as_str(), "e.gguf_file"]);
    }

    #[test]
    fn every_platform_pins_the_same_unridden_release() {
        let m = Manifest::pinned();
        let names: Vec<&str> = m.runtime.workers.iter().map(|w| w.artifact.url.rsplit('/').next().unwrap()).collect();
        assert_eq!(
            names,
            [
                "unridden-worker-0.5.0-linux-x64-cpu.tar.gz",
                "unridden-worker-0.5.0-linux-x64-cuda12.tar.gz",
                "unridden-worker-0.5.0-linux-x64-cuda13.tar.gz",
                "unridden-worker-0.5.0-macos-arm64-metal.tar.gz",
            ]
        );
        assert!(m.runtime.workers.iter().all(|w| w.artifact.url.contains("/releases/download/v0.5.0/")));
        assert!(m.runtime.source.url.ends_with(&m.runtime.commit));
        assert_eq!(m.runtime.worker(MACOS_ARM64, Flavor::Metal).unwrap().size, 3_848_346);
        assert!(m.runtime.uv(MACOS_ARM64).unwrap().url.ends_with("uv-aarch64-apple-darwin.tar.gz"));
        assert_eq!(m.runtime.worker(LINUX_X64, Flavor::Metal), None);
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
