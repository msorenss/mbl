//! Which model takes the singer out, and how long it takes on this computer.
//!
//! "Fast" is Spleeter, "Best quality" is HTDemucs. The administrator chooses; until then the fast one is
//! used when it is installed. The time shown is what the last separation (or a short measurement)
//! took here, or a guide value from a Raspberry Pi 5 until there is one.

use mbl_ai::spleeter::{self, MaskModel};
use mbl_ai::stems;

use super::*;

const CHOSEN: &str = "karaoke.stem_model";
const SPEED: &str = "karaoke.stem_speed";
/// Shorter sounds say little about the speed.
const MEASURE_FROM_SECONDS: f32 = 30.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum StemModelId {
    /// Spleeter.
    Fast,
    /// HTDemucs.
    Best,
}

impl StemModelId {
    pub const ALL: [Self; 2] = [Self::Fast, Self::Best];

    fn as_str(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Best => "best",
        }
    }

    /// Seconds per minute of music on a Raspberry Pi 5 (measured 2026-12-25, two threads).
    fn guide(self) -> f32 {
        match self {
            Self::Fast => 10.0,
            Self::Best => 142.0,
        }
    }

    /// Memory while it works, measured on the same Raspberry Pi 5.
    pub(super) fn memory_bytes(self) -> u64 {
        match self {
            Self::Fast => 800_000_000,
            Self::Best => 4_800_000_000,
        }
    }

    /// The model that made a stored result, from its engine's name.
    pub(super) fn of_engine(engine: &str) -> Self {
        if engine.contains("spleeter") { Self::Fast } else { Self::Best }
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StemModelInfo {
    pub id: StemModelId,
    /// `Spleeter` or `HTDemucs`.
    pub name: String,
    /// Ready to use: the model and ONNX Runtime are installed.
    pub installed: bool,
    /// Time for one minute of music.
    pub seconds_per_minute: f32,
    /// The time was measured on this computer; otherwise it is a guide from a Raspberry Pi 5.
    pub measured: bool,
    pub download_bytes: u64,
    /// Memory it takes while it works.
    pub memory_bytes: u64,
    /// This computer has less than twice that memory, so it may run out.
    pub low_memory: bool,
}

/// The models for voice separation and the one in use.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StemModels {
    /// Used for new separations; none when nothing is installed.
    pub in_use: Option<StemModelId>,
    pub models: Vec<StemModelInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChooseStemModel {
    pub model: StemModelId,
}

/// An opened model.
#[derive(Clone)]
pub(super) enum VocalModel {
    Fast(Arc<dyn MaskModel>),
    Best(Arc<dyn StemModel>),
}

impl VocalModel {
    pub(super) fn name(&self) -> String {
        match self {
            Self::Fast(model) => model.name(),
            Self::Best(model) => model.name(),
        }
    }

    pub(super) fn uses_gpu(&self) -> bool {
        matches!(self, Self::Best(model) if model.uses_gpu())
    }

    pub(super) fn separate(
        &self,
        left: &[f32],
        right: &[f32],
        progress: &mut dyn FnMut(f32) -> bool,
    ) -> std::result::Result<[Vec<f32>; 2], String> {
        match self {
            Self::Fast(m) => spleeter::separate_vocals(m.as_ref(), left, right, progress),
            Self::Best(m) => stems::separate_vocals(m.as_ref(), left, right, progress),
        }
    }

    /// Samples that keep the network busy for a whole number of its blocks.
    fn measure_samples(&self) -> usize {
        match self {
            Self::Fast(_) => (2 * spleeter::FRAMES - 1) * 1024,
            Self::Best(_) => stems::SEGMENT * 3 / 4,
        }
    }
}

fn seconds_of(samples: usize) -> f32 {
    samples as f32 / SAMPLE_RATE as f32
}

impl StemService {
    fn settings_repo(&self) -> mbl_db::repo::settings::SettingsRepo {
        mbl_db::repo::settings::SettingsRepo::new(self.db.clone())
    }

    /// The models that can be used now.
    pub(super) async fn usable(&self) -> Vec<StemModelId> {
        let stand_ins = self.stand_ins.read().map(|m| m.clone()).unwrap_or_default();
        if !stand_ins.is_empty() {
            return StemModelId::ALL
                .into_iter()
                .filter(|id| stand_ins.iter().any(|(i, _)| i == id))
                .collect();
        }
        let files = self.ai.voice_separation().await;
        StemModelId::ALL
            .into_iter()
            .filter(|id| match (id, &files) {
                (_, None) => false,
                (StemModelId::Fast, Some(f)) => f.fast.is_some(),
                (StemModelId::Best, Some(f)) => f.best.is_some(),
            })
            .collect()
    }

    /// The model for a new separation: the chosen one when installed, otherwise the other.
    pub(super) async fn in_use(&self) -> Option<StemModelId> {
        let usable = self.usable().await;
        let chosen = self.setting(CHOSEN).await;
        usable
            .iter()
            .find(|id| Some(id.as_str()) == chosen.as_deref())
            .or_else(|| usable.first())
            .copied()
    }

    pub async fn models(&self, actor: &Actor) -> Result<StemModels> {
        actor.require_admin()?;
        let usable = self.usable().await;
        let memory = mbl_platform::system::total_memory_bytes();
        let mut models = Vec::new();
        for id in StemModelId::ALL {
            let measured = self
                .setting(&format!("{SPEED}.{}", id.as_str()))
                .await
                .and_then(|v| v.parse::<f32>().ok());
            models.push(StemModelInfo {
                id,
                name: match id {
                    StemModelId::Fast => "Spleeter",
                    StemModelId::Best => "HTDemucs",
                }
                .into(),
                installed: usable.contains(&id),
                seconds_per_minute: measured.unwrap_or(id.guide()),
                measured: measured.is_some(),
                download_bytes: crate::ai_engines::voice_model_bytes(id == StemModelId::Fast),
                memory_bytes: id.memory_bytes(),
                low_memory: memory.is_some_and(|m| m < 2 * id.memory_bytes()),
            });
        }
        Ok(StemModels { in_use: self.in_use().await, models })
    }

    /// Use `model` for new separations.
    pub async fn choose_model(&self, actor: &Actor, model: StemModelId) -> Result<StemModels> {
        actor.require_admin()?;
        if !self.usable().await.contains(&model) {
            return Err(Error::Validation("Install the model on the AI page first".into()));
        }
        self.settings_repo().set(CHOSEN, model.as_str()).await?;
        self.models(actor).await
    }

    /// Runs `model` on a short noise to see how fast this computer is.
    pub async fn measure_model(&self, actor: &Actor, model: StemModelId) -> Result<StemModels> {
        actor.require_admin()?;
        if self.work.lock().is_ok_and(|w| w.values().any(|w| matches!(w, Work::Running(_)))) {
            return Err(Error::Conflict("a song is being separated now".into()));
        }
        let opened = self.open_model(model).await?;
        let seconds = tokio::task::spawn_blocking(move || {
            let mut x = 1u32;
            let noise: Vec<f32> = (0..opened.measure_samples())
                .map(|_| {
                    x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (x >> 8) as f32 / 33_554_432.0 - 0.25
                })
                .collect();
            let started = std::time::Instant::now();
            opened.separate(&noise, &noise, &mut |_| true)?;
            Ok::<_, String>(started.elapsed().as_secs_f32() * 60.0 / seconds_of(noise.len()))
        })
        .await
        .map_err(Error::internal)?
        .map_err(Error::External)?;
        self.save_speed(model, seconds).await;
        self.models(actor).await
    }

    /// Remembers how long a finished separation of `samples` took.
    pub(super) async fn note_speed(&self, model: StemModelId, samples: usize, took: f32) {
        let length = seconds_of(samples);
        if length >= MEASURE_FROM_SECONDS {
            self.save_speed(model, took * 60.0 / length).await;
        }
    }

    async fn save_speed(&self, model: StemModelId, seconds_per_minute: f32) {
        let key = format!("{SPEED}.{}", model.as_str());
        let value = format!("{seconds_per_minute:.1}");
        if let Err(error) = self.settings_repo().set(&key, &value).await {
            tracing::warn!(target: "mbl::ai", %error, "could not save the separation's speed");
        }
    }

    /// The opened model; opening takes seconds, so the last one is kept.
    pub(super) async fn open_model(&self, id: StemModelId) -> Result<VocalModel> {
        if let Some((_, model)) =
            self.stand_ins.read().ok().and_then(|m| m.iter().find(|(i, _)| *i == id).cloned())
        {
            return Ok(model);
        }
        let missing = || Error::Validation("Install the model on the AI page first".into());
        let files = self.ai.voice_separation().await.ok_or_else(missing)?;
        let mut cached = self.model.lock().await;
        if let Some((opened_id, opened)) = cached.as_ref()
            && *opened_id == id
        {
            return Ok(opened.clone());
        }
        #[cfg(feature = "onnx")]
        {
            // Small ARM boards are faster with two threads than with all four (measured).
            let threads = std::thread::available_parallelism().map_or(2, |n| n.get().min(4));
            let threads = if cfg!(target_arch = "aarch64") { threads.min(2) } else { threads };
            let opened = match id {
                StemModelId::Fast => {
                    let (voice, backing) = files.fast.ok_or_else(missing)?;
                    tokio::task::spawn_blocking(move || {
                        mbl_ai::onnx::SpleeterOnnx::open(&files.library, &voice, &backing, threads)
                            .map(|m| VocalModel::Fast(Arc::new(m)))
                    })
                    .await
                }
                StemModelId::Best => {
                    let model = files.best.ok_or_else(missing)?;
                    tokio::task::spawn_blocking(move || {
                        mbl_ai::onnx::HtDemucsOnnx::open(&files.library, &model, files.directml)
                            .map(|m| VocalModel::Best(Arc::new(m)))
                    })
                    .await
                }
            }
            .map_err(Error::internal)?
            .map_err(Error::External)?;
            *cached = Some((id, opened.clone()));
            Ok(opened)
        }
        #[cfg(not(feature = "onnx"))]
        {
            let _ = (files, &mut cached);
            Err(Error::Unavailable("built without ONNX Runtime".into()))
        }
    }
}
