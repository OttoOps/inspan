use serde::{Deserialize, Serialize};

pub const LINUX_X64: &str = "linux-x64";
pub const MACOS_ARM64: &str = "macos-arm64";
pub const MACOS_X64: &str = "macos-x64";
pub const GIB: u64 = 1 << 30;
pub const GEMMA_API_MODEL: &str = "local-gemma-unridden-v1";
pub const GLIMMER_API_MODEL: &str = "local-muse-glimmer-unridden-v1";
pub const UD_Q4_K_XL: &str = "ud-q4-k-xl";
pub const NVFP4: &str = "nvfp4";

const UNRIDDEN_VERSION: &str = "0.6.1";
const UNRIDDEN_COMMIT: &str = "ce153f2d0e31637f65389f45e92e6204b3265935";
pub(crate) fn worker_manifest(archive: &str) -> Option<&'static str> {
    match archive {
        "cdc4a4060eeadfc2596d3d045d0dfef91394dde737ad0af615b05499fa297f1c" => {
            Some("4dbd1f3dce8c16aca81161adfa5ba1703cf2156316a1f962ac6f432292a41867")
        }
        "9062008619bc7bf711dad5cb09c7c3111ae4650e55f8b150814515661d4c208b" => {
            Some("6bd624b04dc3db7cbee7f44d98626d86b3fbaa5d0607899ddfaacfbd902a6899")
        }
        "98464c8c2450084aa76f23cdbf3ef11d461b2a9c1b0c1bc9bf6136b3174fe604" => {
            Some("4d6a1e61f39927676718c014342f6d180321bb64fc037c90f98a5562be2ef4a5")
        }
        "58ebfabd7737406d526dad300e7149ded1bdd247ab60bbe584c8c4cd516dea0f" => {
            Some("6fd49c1dbf0a0e09f241c29733b0cd8d737af379870732a200f79553fd594b1a")
        }
        _ => None,
    }
}

const UV_RELEASE: &str = "https://github.com/astral-sh/uv/releases/download/0.13.13";
const WORKER_LICENSE: &str = "Apache-2.0 (Unridden), with llama.cpp (MIT)";
const CUDA_WORKER_LICENSE: &str =
    "Apache-2.0 (Unridden), with llama.cpp (MIT) and NVIDIA CUDA runtime libraries (NVIDIA CUDA EULA)";
const INTEL_MAC_REFUSED: &str = "Sidepull publishes its macOS worker for Apple Silicon (macos-arm64) only, so inspan \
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

/// What a quant needs from the device the worker runs it on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HardwareRequirement {
    Any,
    CudaCompute { major: u32, minor: u32 },
    Metal,
}

impl HardwareRequirement {
    pub fn describe(self) -> String {
        match self {
            HardwareRequirement::Any => "any device".into(),
            HardwareRequirement::CudaCompute { major, minor } => {
                format!("an NVIDIA GPU with compute capability {major}.{minor} or newer under the CUDA worker")
            }
            HardwareRequirement::Metal => "the Apple GPU under the Metal worker".into(),
        }
    }
}

/// What the device a worker runs on can do: the compute capability of the NVIDIA GPU a CUDA worker runs on, or
/// the Apple GPU a Metal worker runs on. The CPU has neither.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HardwareCapabilities {
    pub cuda_compute: Option<(u32, u32)>,
    pub metal: bool,
}

impl HardwareCapabilities {
    pub fn cpu() -> HardwareCapabilities {
        HardwareCapabilities::default()
    }

    pub fn cuda(compute: (u32, u32)) -> HardwareCapabilities {
        HardwareCapabilities { cuda_compute: Some(compute), metal: false }
    }

    pub fn metal() -> HardwareCapabilities {
        HardwareCapabilities { cuda_compute: None, metal: true }
    }

    pub fn meets(self, need: HardwareRequirement) -> bool {
        match need {
            HardwareRequirement::Any => true,
            HardwareRequirement::CudaCompute { major, minor } => {
                self.cuda_compute.is_some_and(|cc| cc >= (major, minor))
            }
            HardwareRequirement::Metal => self.metal,
        }
    }

    pub fn describe(self) -> String {
        match (self.cuda_compute, self.metal) {
            (Some((major, minor)), _) => format!("an NVIDIA GPU with compute capability {major}.{minor}"),
            (None, true) => "the Apple GPU".into(),
            (None, false) => "the CPU".into(),
        }
    }
}

/// One quantization of a model: its primary GGUF, the shards beside it, and the device it needs.
#[derive(Clone, Debug)]
pub struct Quant {
    pub id: String,
    pub name: String,
    pub file: String,
    pub requires: HardwareRequirement,
    pub metal_memory: Option<u64>,
    pub artifact: Artifact,
    pub shards: Vec<Shard>,
}

impl Quant {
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

    /// The memory to leave free for this quant on `platform`, where it is known: on Apple Silicon, what was
    /// measured with the GPU at the default 2048-token context plus the shards, which share the same unified memory;
    /// elsewhere the shards alone, which the worker keeps in host memory whichever device runs the rest.
    pub fn memory(&self, platform: &str) -> Option<u64> {
        let shards = self.shard_bytes();
        if platform == MACOS_ARM64 {
            self.metal_memory.map(|m| m.saturating_add(shards))
        } else {
            (shards > 0).then_some(shards)
        }
    }
}

/// A model and its quants, the quant inspan prefers first. Every quant answers as the same API model.
#[derive(Clone, Debug)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub api_model: String,
    pub hardware: String,
    pub metal_hardware: String,
    pub quants: Vec<Quant>,
}

impl Model {
    pub fn hardware(&self, platform: &str) -> &str {
        if platform == MACOS_ARM64 { &self.metal_hardware } else { &self.hardware }
    }

    pub fn quant(&self, id: &str) -> Option<&Quant> {
        self.quants.iter().find(|q| q.id == id)
    }

    /// The quant inspan installs on a device with `caps` when none is asked for: the first, in the order the
    /// catalog prefers them, that the device can run.
    pub fn pick(&self, caps: HardwareCapabilities) -> Option<&Quant> {
        self.quants.iter().find(|q| caps.meets(q.requires))
    }

    /// Muse Glimmer 1.5 30B, Apache-2.0, from Unsloth's GGUF repository. NVFP4 runs on Blackwell NVIDIA GPUs
    /// (compute capability 10.0 or newer) through the CUDA worker, and UD-Q4_K_XL everywhere else.
    pub fn muse_glimmer_1_5_30b() -> Model {
        let revision = "2dd5a0f81302c37277e463196ef0f0fe71d331ee";
        let gguf =
            |file: &str| format!("https://huggingface.co/unsloth/Muse-Glimmer-1.5-30B-GGUF/resolve/{revision}/{file}");
        let quant = |id: &str, name: &str, file: &str, requires, metal_memory, size, sha256: &str| Quant {
            id: id.into(),
            name: name.into(),
            file: file.into(),
            requires,
            metal_memory,
            artifact: Artifact::new(&format!("model-glimmer-1.5-30b-{id}"), &gguf(file), size, sha256, "Apache-2.0"),
            shards: Vec::new(),
        };
        Model {
            id: "glimmer-1.5-30b".into(),
            name: "Muse Glimmer 1.5 30B".into(),
            api_model: GLIMMER_API_MODEL.into(),
            hardware:
                "NVFP4 needs a supported Blackwell GPU. UD-Q4_K_XL also runs on older supported GPUs and the CPU."
                    .into(),
            metal_hardware: "Runs UD-Q4_K_XL on the Apple GPU through Metal.".into(),
            quants: vec![
                quant(
                    NVFP4,
                    "NVFP4",
                    "Muse-Glimmer-1.5-30B-NVFP4.gguf",
                    HardwareRequirement::CudaCompute { major: 10, minor: 0 },
                    None,
                    16_358_746_144,
                    "5d663ba8062efe86452504283ce17ade96e9696582b7a2e82a712dfb21308a24",
                ),
                quant(
                    UD_Q4_K_XL,
                    "UD-Q4_K_XL",
                    "Muse-Glimmer-1.5-30B-UD-Q4_K_XL.gguf",
                    HardwareRequirement::Any,
                    Some(16 * GIB),
                    15_686_273_120,
                    "638bff03d01a73b9a6efb869f8044e629f42664e947d1fc41956cdc192d584fa",
                ),
            ],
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
        let release = format!("https://github.com/OttoOps/sidepull/releases/download/v{UNRIDDEN_VERSION}");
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
                    &format!("{release}/sidepull-source-{UNRIDDEN_VERSION}.tar.gz"),
                    2_401_804,
                    "aae687c58ec60b61a36110a9e46da082546b474a4d4a3dd9397401b60756c651",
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
                        5_763_323,
                        "cdc4a4060eeadfc2596d3d045d0dfef91394dde737ad0af615b05499fa297f1c",
                    ),
                    worker(
                        LINUX_X64,
                        Flavor::Cuda12,
                        849_318_835,
                        "9062008619bc7bf711dad5cb09c7c3111ae4650e55f8b150814515661d4c208b",
                    ),
                    worker(
                        LINUX_X64,
                        Flavor::Cuda13,
                        693_476_139,
                        "98464c8c2450084aa76f23cdbf3ef11d461b2a9c1b0c1bc9bf6136b3174fe604",
                    ),
                    worker(
                        MACOS_ARM64,
                        Flavor::Metal,
                        5_565_135,
                        "58ebfabd7737406d526dad300e7149ded1bdd247ab60bbe584c8c4cd516dea0f",
                    ),
                ],
            },
            models: vec![
                Model {
                    id: "e4b".into(),
                    name: "Gemma 4 E4B".into(),
                    api_model: GEMMA_API_MODEL.into(),
                    hardware: "The smaller, faster option. Runs on an NVIDIA GPU or, slowly, on the CPU; Sidepull has \
                               not qualified a minimum GPU memory size."
                        .into(),
                    metal_hardware: "The smaller, faster option. Runs on the Apple GPU through Metal.".into(),
                    quants: vec![ud_q4_k_xl(
                        "gemma-4-E4B-it-UD-Q4_K_XL.gguf",
                        6 * GIB,
                        Artifact::new(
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
                    )],
                },
                Model {
                    id: "26b-a4b".into(),
                    name: "Gemma 4 26B-A4B".into(),
                    api_model: GEMMA_API_MODEL.into(),
                    hardware: "The more accurate option. Needs about 18 GiB of free GPU memory at the default \
                               2048-token context, or runs slowly on the CPU."
                        .into(),
                    metal_hardware: "The more accurate option. Runs on the Apple GPU through Metal.".into(),
                    quants: vec![ud_q4_k_xl(
                        "gemma-4-26B-A4B-it-UD-Q4_K_XL.gguf",
                        18 * GIB,
                        Artifact::new(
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
                    )],
                },
                Model::muse_glimmer_1_5_30b(),
            ],
            refused: vec![(MACOS_X64.into(), INTEL_MAC_REFUSED.into())],
        }
    }
}

fn ud_q4_k_xl(file: &str, metal_memory: u64, artifact: Artifact) -> Quant {
    Quant {
        id: UD_Q4_K_XL.into(),
        name: "UD-Q4_K_XL".into(),
        file: file.into(),
        requires: HardwareRequirement::Any,
        metal_memory: Some(metal_memory),
        artifact,
        shards: Vec::new(),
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
        all.extend(m.models.iter().flat_map(|m| &m.quants).flat_map(|q| q.files().map(|(_, a)| a)));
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
            assert!(model.pick(HardwareCapabilities::cpu()).is_some(), "{}: some quant runs on the CPU", model.id);
            let ids: std::collections::BTreeSet<&str> = model.quants.iter().map(|q| q.id.as_str()).collect();
            assert_eq!(ids.len(), model.quants.len(), "{}: every quant has its own id", model.id);
            for q in &model.quants {
                let names: std::collections::BTreeSet<&str> = q.files().map(|(f, _)| f).collect();
                assert_eq!(names.len(), q.shards.len() + 1, "{} {}: every file has its own name", model.id, q.id);
                assert!(q.shards.len() <= 1, "{} {}: Sidepull's serve takes one --shard", model.id, q.id);
            }
        }
    }

    #[test]
    fn shards_count_toward_the_size_and_the_host_memory() {
        let mut m = Manifest::pinned().models[0].quants[0].clone();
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
                "unridden-worker-0.6.1-linux-x64-cpu.tar.gz",
                "unridden-worker-0.6.1-linux-x64-cuda12.tar.gz",
                "unridden-worker-0.6.1-linux-x64-cuda13.tar.gz",
                "unridden-worker-0.6.1-macos-arm64-metal.tar.gz",
            ]
        );
        let release = format!("https://github.com/OttoOps/sidepull/releases/download/v{UNRIDDEN_VERSION}/");
        assert!(m.runtime.workers.iter().all(|w| w.artifact.url.starts_with(&release)));
        assert_eq!(
            m.runtime.source.url,
            "https://github.com/OttoOps/sidepull/releases/download/v0.6.1/sidepull-source-0.6.1.tar.gz"
        );
        let pin = format!("git+https://github.com/OttoOps/sidepull?tag=v{UNRIDDEN_VERSION}#{UNRIDDEN_COMMIT}");
        assert!(include_str!("../Cargo.lock").contains(&pin));
        assert_eq!(m.runtime.worker(MACOS_ARM64, Flavor::Metal).unwrap().size, 5_565_135);
        assert!(m.runtime.uv(MACOS_ARM64).unwrap().url.ends_with("uv-aarch64-apple-darwin.tar.gz"));
        assert_eq!(m.runtime.worker(LINUX_X64, Flavor::Metal), None);
    }

    #[test]
    fn glimmer_pins_both_quants_from_one_unsloth_revision() {
        let manifest = Manifest::pinned();
        let g = manifest.model("glimmer-1.5-30b").unwrap();
        assert_eq!((g.api_model.as_str(), g.quants.len()), (GLIMMER_API_MODEL, 2));
        let pinned: Vec<(&str, &str, u64, &str)> = g
            .quants
            .iter()
            .map(|q| (q.id.as_str(), q.file.as_str(), q.artifact.size, q.artifact.sha256.as_str()))
            .collect();
        assert_eq!(
            pinned,
            [
                (
                    NVFP4,
                    "Muse-Glimmer-1.5-30B-NVFP4.gguf",
                    16_358_746_144,
                    "5d663ba8062efe86452504283ce17ade96e9696582b7a2e82a712dfb21308a24"
                ),
                (
                    UD_Q4_K_XL,
                    "Muse-Glimmer-1.5-30B-UD-Q4_K_XL.gguf",
                    15_686_273_120,
                    "638bff03d01a73b9a6efb869f8044e629f42664e947d1fc41956cdc192d584fa"
                ),
            ]
        );
        for q in &g.quants {
            let want = format!(
                "https://huggingface.co/unsloth/Muse-Glimmer-1.5-30B-GGUF/resolve/2dd5a0f81302c37277e463196ef0f0fe71d331ee/{}",
                q.file
            );
            assert_eq!((q.artifact.url.as_str(), q.artifact.license.as_str()), (want.as_str(), "Apache-2.0"));
        }
    }

    #[test]
    fn only_a_blackwell_cuda_device_picks_nvfp4() {
        let manifest = Manifest::pinned();
        let g = manifest.model("glimmer-1.5-30b").unwrap();
        let pick = |caps| g.pick(caps).map(|q| q.id.as_str());
        assert_eq!(pick(HardwareCapabilities::cuda((10, 0))), Some(NVFP4));
        assert_eq!(pick(HardwareCapabilities::cuda((12, 0))), Some(NVFP4));
        for caps in [
            HardwareCapabilities::cuda((9, 0)),
            HardwareCapabilities::cuda((8, 9)),
            HardwareCapabilities::cpu(),
            HardwareCapabilities::metal(),
        ] {
            assert_eq!(pick(caps), Some(UD_Q4_K_XL), "{caps:?}");
            assert!(!caps.meets(g.quant(NVFP4).unwrap().requires), "{caps:?}");
        }
        assert!(HardwareCapabilities::metal().meets(HardwareRequirement::Metal));
        assert!(!HardwareCapabilities::cuda((12, 0)).meets(HardwareRequirement::Metal));
        for id in ["e4b", "26b-a4b"] {
            let gemma = manifest.model(id).unwrap();
            assert_eq!(gemma.pick(HardwareCapabilities::cuda((12, 0))).map(|q| q.id.as_str()), Some(UD_Q4_K_XL));
        }
    }

    #[test]
    fn a_quant_metal_cannot_run_has_no_metal_memory() {
        let manifest = Manifest::pinned();
        let g = manifest.model("glimmer-1.5-30b").unwrap();
        assert_eq!(g.quant(NVFP4).unwrap().memory(MACOS_ARM64), None);
        assert_eq!(g.quant(UD_Q4_K_XL).unwrap().memory(MACOS_ARM64), Some(16 * GIB));
        assert_eq!(g.quant(UD_Q4_K_XL).unwrap().memory(LINUX_X64), None);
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
