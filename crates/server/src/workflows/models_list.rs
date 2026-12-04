//! `models_list`: the models of a family on the stage, as the user asked to
//! see them: the installed ones first (the one in use marked, by the rule
//! of every list, [`crate::current`]), then those that can be installed,
//! with their licence and size (facts only, never a speed or accuracy
//! claim). A voice or speech-to-text model available to install has an
//! Install action, by click or by voice ("install Whisper large"), which
//! files the normal install request ([`crate::model_install::resolve`],
//! then [`ModelInstallHost::file`]): the user confirms the licence on its
//! trusted card, nothing downloads before. Language models, cleaners and
//! the voice detector are listed but installed elsewhere (the assistant's
//! settings, or on first use).
//!
//! | step | answer | next |
//! |---|---|---|
//! | `models-list` | `install-<n>` (an available item's Install), `use-<n>` (an installed item's Use), `show_all` (the whole list when a query narrowed it), `close` | done (the install card is shown, a voice chosen) / the same step |
//!
//! An installed model that is not the one in use has Use, by click or by
//! voice ("use Whisper base", "use the second one"): a speech-to-text model
//! becomes the active one ([`ModelUseHost::use_speech_to_text`], the Models
//! screen's path), a voice model goes through "use model X"
//! ([`ModelUseHost::use_voice`]: the voice last used with it, else the
//! chooser, handed over). Model choices are the user's: the model's press of
//! a speech-to-text Use files the same "use it" request card as
//! `request_model_install` ([`ModelsListHost::request_use`]), never switches.
//!
//! Started by the model (`workflow_start models_list {family, query}`) or
//! in code by a short request ("show me the speech recognition models",
//! cs-agent `voice_commands::window_command`). The list is the user's to
//! read: only its prompt reaches the model.

use async_trait::async_trait;
use cs_engine::facts::{Family, ModelFact};
use cs_lang::lex::models_list as w;
use cs_lang::{Lang, mt, tr, trn};
use serde_json::{Map, Value, json};
use std::sync::Arc;

use super::{Ctx, Expect, Input, Next, Opt, Step, Workflow, WorkflowDef, intent, known, voice};
use crate::current::{Role, mark_item};
use crate::model_install::{ModelInstallHost, fits, resolve};
use crate::models_tool::{ModelFacts, ordered};
use crate::stage::protocol::Node;
use crate::studio::{ApiResult, Studio};

/// The app's side.
#[async_trait]
pub trait ModelsListHost: Send + Sync + 'static {
    /// Every model the app knows, installed or not.
    async fn facts(&self) -> ApiResult<ModelFacts>;
    /// The model of the voice the assistant speaks with (marked in use).
    async fn assistant_model(&self) -> Option<String>;
    /// The default model for new voices (marked default).
    async fn default_model(&self) -> Option<String>;
    /// Files the install request of model `id` (a trusted card the user
    /// confirms); downloads nothing.
    async fn request_install(&self, id: &str) -> ApiResult<()>;
    /// Files the request to use installed model `id` (the trusted "use it"
    /// card the user confirms); changes nothing by itself.
    async fn request_use(&self, id: &str) -> ApiResult<()>;
    /// Whether an installed model of family `f` can be made the one in use
    /// from the list.
    fn can_use(&self, f: Family) -> bool;
    /// The user made installed speech-to-text model `id` the active one.
    async fn use_speech_to_text(&self, id: &str) -> ApiResult<()>;
    /// The user asked to use voice model `id`.
    async fn use_voice(&self, id: &str) -> ApiResult<VoiceUse>;
}

/// What "use voice model X" did ([`crate::voice_model`]'s branches).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceUse {
    /// The assistant speaks with this voice now (the app confirms it aloud,
    /// with that voice).
    Switched { voice: String },
    /// A voice of that model is the assistant's already.
    Already,
    /// Not installed: its install request was filed.
    InstallRequested,
    /// Never used: the user chooses a voice (`choose_voice_for_model`,
    /// handed over by the list). Nothing was started.
    Choose,
}

/// Making an installed model the one in use: the user's own act (a click,
/// an order matched in code), implemented by the app.
#[async_trait]
pub trait ModelUseHost: Send + Sync + 'static {
    async fn use_speech_to_text(&self, id: &str) -> ApiResult<()>;
    /// Must not start a workflow (the list's engine lock is held): the
    /// chooser is [`VoiceUse::Choose`], handed over by the list.
    async fn use_voice(&self, id: &str) -> ApiResult<VoiceUse>;
}

/// The host over a [`Studio`], the install requests and the app's use of a
/// model: what the app and the tests use.
pub struct StudioModels {
    pub studio: Arc<dyn Studio>,
    pub installs: Arc<dyn ModelInstallHost>,
    /// `None`: installed models have no Use.
    pub uses: Option<Arc<dyn ModelUseHost>>,
}

impl StudioModels {
    fn uses(&self) -> ApiResult<&Arc<dyn ModelUseHost>> {
        self.uses
            .as_ref()
            .ok_or_else(|| crate::ApiError::unavailable(mt!(workflows::models_list::NO_USE)))
    }
}

#[async_trait]
impl ModelsListHost for StudioModels {
    async fn facts(&self) -> ApiResult<ModelFacts> {
        self.studio.model_facts().await
    }
    async fn assistant_model(&self) -> Option<String> {
        let id = self.studio.assistant_voice_id().await?;
        self.studio
            .voices()
            .await
            .into_iter()
            .find(|v| v.id == id)
            .map(|v| v.model.as_str().to_string())
    }
    async fn default_model(&self) -> Option<String> {
        self.studio
            .default_voice_model()
            .await
            .map(|m| m.as_str().to_string())
    }
    async fn request_install(&self, id: &str) -> ApiResult<()> {
        // Then offered for use, as the tool's default does.
        let m = resolve(&*self.studio, id, &[], true).await?;
        self.installs.file(m).await.map(|_| ())
    }
    async fn request_use(&self, id: &str) -> ApiResult<()> {
        let m = resolve(&*self.studio, id, &[], true).await?;
        self.installs.file(m).await.map(|_| ())
    }
    fn can_use(&self, f: Family) -> bool {
        self.uses.is_some() && matches!(f, Family::Voice | Family::SpeechToText)
    }
    async fn use_speech_to_text(&self, id: &str) -> ApiResult<()> {
        self.uses()?.use_speech_to_text(id).await
    }
    async fn use_voice(&self, id: &str) -> ApiResult<VoiceUse> {
        self.uses()?.use_voice(id).await
    }
}

/// A family as the arguments name it.
pub fn family_named(s: &str) -> Option<Family> {
    Some(match s.trim() {
        "voice" | "tts" | "text_to_speech" => Family::Voice,
        "speech_to_text" | "stt" | "speech-to-text" | "transcription" => Family::SpeechToText,
        "language" | "llm" => Family::Language,
        "cleaner" | "cleaners" => Family::Cleaner,
        "voice_detector" | "vad" => Family::VoiceDetector,
        _ => return None,
    })
}

/// The argument's name of a family.
pub fn family_key(f: Family) -> &'static str {
    match f {
        Family::Voice => "voice",
        Family::SpeechToText => "speech_to_text",
        Family::Language => "language",
        Family::Cleaner => "cleaner",
        Family::VoiceDetector => "voice_detector",
    }
}

/// The answer of a name no model of the list fits (said or relayed).
const NONE_FITS: &str = "none-fits";
/// The answer of a name only installed models fit, to an Install: those
/// installed models' indices follow (`installed:1,3`).
const INSTALLED: &str = "installed:";
/// A Use said for a model only available models fit: the list narrowed to
/// them (`not-installed:<words>`).
const NOT_INSTALLED: &str = "not-installed:";
/// A Use said that several installed models fit.
const SEVERAL_INSTALLED: &str = "several-installed";
/// The model's press of a speech-to-text Use: its request card.
const REQUEST_USE: &str = "request-use-";

/// The families whose models an install request covers
/// ([`crate::model_install::ModelKind`]).
fn installable(f: Family) -> bool {
    matches!(f, Family::Voice | Family::SpeechToText)
}

pub struct Def {
    pub host: Arc<dyn ModelsListHost>,
}

#[async_trait]
impl WorkflowDef for Def {
    fn name(&self) -> &'static str {
        "models_list"
    }
    fn description(&self) -> String {
        mt!(workflows::models_list::DESCRIPTION)
    }
    fn args_help(&self) -> String {
        mt!(workflows::models_list::ARGS)
    }
    fn params(&self) -> &'static [super::params::Param] {
        use super::params::{Param, Ty};
        // `family`: voice, speech_to_text, language, cleaner,
        // voice_detector; `query`: the words a model was named by.
        const P: &[Param] = &[
            Param::new("family", Ty::Choice, "models-list").options(&[
                "voice",
                "speech_to_text",
                "language",
                "cleaner",
                "voice_detector",
            ]),
            Param::new("query", Ty::Text, "models-list"),
        ];
        P
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let family = match args.get("family").and_then(Value::as_str) {
            None | Some("") | Some("all") => None,
            Some(f) => Some(family_named(f).ok_or_else(|| mt!(workflows::models_list::ARGS))?),
        };
        let query = args
            .get("query")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .map(String::from);
        let mut list = ModelsList {
            host: self.host.clone(),
            lang: ctx.lang,
            family,
            installed: Vec::new(),
            available: Vec::new(),
            query: None,
            notice: None,
            said: None,
            language: ctx.lang.code().to_string(),
        };
        list.reload().await?;
        list.narrow(query);
        Ok(Box::new(list))
    }
}

/// One model as the list shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub family: Family,
    pub licence: String,
    /// Its download (not installed) or its size on disk.
    pub bytes: u64,
    pub roles: Vec<Role>,
    pub loaded: bool,
    /// A voice model: whether it clones (else ready-made voices only).
    pub clones: Option<bool>,
    /// Its place for the user's language.
    pub fit: LanguageFit,
    /// A speech-to-text model's rank among the recommendations for the
    /// user's language (catalogue data, `stt-models/recommended.toml`):
    /// first within its group, in that order.
    pub recommended: Option<usize>,
    /// It does not fit this computer: (needed, available, total) bytes.
    pub too_large: Option<(u64, Option<u64>, Option<u64>)>,
    /// Behaviours measured on it, declared by its entry (`SttCaution`).
    pub cautions: Vec<cs_engine::stt::SttCaution>,
}

/// Where a model stands for the user's language, from its declared facts
/// (`ModelFact::optimised_for`, `ModelFact::languages`): the order of the
/// list's groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LanguageFit {
    /// Trained or fine-tuned for that language.
    MadeFor,
    /// A general model that covers it (or is not limited to a list).
    General,
    /// Does not cover it.
    Other,
}

pub fn language_fit(m: &ModelFact, language: &str) -> LanguageFit {
    if m.optimised_for.iter().any(|l| l == language) {
        LanguageFit::MadeFor
    } else if m
        .languages
        .as_ref()
        .is_none_or(|l| l.iter().any(|x| x == language))
    {
        LanguageFit::General
    } else {
        LanguageFit::Other
    }
}

fn row(m: &ModelFact, roles: Vec<Role>, language: &str, total: Option<u64>) -> Row {
    let bytes = match (&m.voice, m.installed) {
        (Some(v), false) => v.download_bytes.unwrap_or(m.disk_bytes),
        _ => m.disk_bytes,
    };
    Row {
        id: m.id.clone(),
        name: m.name.clone(),
        family: m.family,
        licence: m.licence.clone(),
        bytes,
        roles,
        loaded: m.loaded == Some(true),
        clones: m.voice.as_ref().map(|v| v.clones),
        fit: language_fit(m, language),
        recommended: (m.family == Family::SpeechToText)
            .then(|| cs_engine::stt::recommended::rank(language, &m.id))
            .flatten(),
        too_large: crate::models_tool::too_large(m, total),
        cautions: m.cautions.clone(),
    }
}

/// The installed models of the scope in display order (the one in use
/// first, then the default, by [`ordered`]; then those made for
/// `language`, the general ones, those that do not cover it), and those not
/// installed in the same language order; within each group the models
/// recommended for `language` first, in their order, then the registry's.
pub fn rows(
    facts: &ModelFacts,
    family: Option<Family>,
    language: &str,
    assistant_model: Option<&str>,
    default_model: Option<&str>,
) -> (Vec<Row>, Vec<Row>) {
    let total = facts.report.machine.total_bytes;
    let scope: Vec<&ModelFact> = facts
        .report
        .models
        .iter()
        .filter(|m| family.is_none_or(|f| m.family == f))
        .collect();
    let installed = ordered(
        scope.iter().copied().filter(|m| m.installed).collect(),
        assistant_model,
        default_model,
    )
    .into_iter()
    .map(|x| row(x.item, x.roles, language, total))
    .collect::<Vec<_>>();
    // The marked ones stay first; a stable sort keeps the rest's order.
    let mut installed = installed;
    installed.sort_by_key(|r| (r.roles.is_empty(), r.fit, rank_key(r)));
    let mut available: Vec<Row> = scope
        .iter()
        .filter(|m| !m.installed)
        .map(|m| row(m, Vec::new(), language, total))
        .collect();
    available.sort_by_key(|r| (r.fit, rank_key(r)));
    (installed, available)
}

/// Recommended first, in their order; the others keep the registry's.
fn rank_key(r: &Row) -> usize {
    r.recommended.unwrap_or(usize::MAX)
}

/// The models of `models` (`(name, id)`, by index) that `words` name:
/// those it fits as written ([`fits`]); else those it fits as speech to text
/// spells it ([`intent::model_name_cost`]), the closest only.
pub fn closest_named(lang: Lang, words: &str, models: &[(&str, &str)]) -> Vec<usize> {
    let exact: Vec<usize> = (0..models.len())
        .filter(|&i| fits(words, models[i].0, models[i].1))
        .collect();
    if !exact.is_empty() {
        return exact;
    }
    let heard: Vec<(usize, usize)> = (0..models.len())
        .filter_map(|i| {
            intent::model_name_cost(lang, words, models[i].0, models[i].1).map(|c| (i, c))
        })
        .collect();
    let best = heard.iter().map(|(_, c)| *c).min();
    heard
        .into_iter()
        .filter(|(_, c)| Some(*c) == best)
        .map(|(i, _)| i)
        .collect()
}

/// [`closest_named`] over the rows `keep` takes (indices into `rows`).
fn closest(rows: &[Row], words: &str, lang: Lang, keep: impl Fn(usize) -> bool) -> Vec<usize> {
    let idx: Vec<usize> = (0..rows.len()).filter(|&i| keep(i)).collect();
    let pairs: Vec<(&str, &str)> = idx
        .iter()
        .map(|&i| (rows[i].name.as_str(), rows[i].id.as_str()))
        .collect();
    closest_named(lang, words, &pairs)
        .into_iter()
        .map(|k| idx[k])
        .collect()
}

struct ModelsList {
    host: Arc<dyn ModelsListHost>,
    lang: Lang,
    family: Option<Family>,
    installed: Vec<Row>,
    available: Vec<Row>,
    /// The words the user named a model by: only the available ones they
    /// fit are shown (all of them when none does).
    query: Option<String>,
    notice: Option<String>,
    /// Said in place of the list's prompt, once: a model just made the one
    /// in use.
    said: Option<String>,
    /// The assistant's language (ISO 639-1): the models made for it first.
    language: String,
}

impl ModelsList {
    /// Reads the models again (after one became the one in use).
    async fn reload(&mut self) -> Result<(), String> {
        let facts = self.host.facts().await.map_err(|e| e.message)?;
        let (installed, available) = rows(
            &facts,
            self.family,
            &self.language,
            self.host.assistant_model().await.as_deref(),
            self.host.default_model().await.as_deref(),
        );
        self.installed = installed;
        self.available = available;
        Ok(())
    }

    /// Installed model `r` has Use: not the one in use, of a family the app
    /// lets the list switch.
    fn usable(&self, r: &Row) -> bool {
        !r.roles.contains(&Role::InUse) && self.host.can_use(r.family)
    }

    /// The installed models `words` name: those it fits as written; else
    /// those it fits as heard, the closest only.
    fn named_installed(&self, words: &str) -> Vec<usize> {
        closest(&self.installed, words, self.lang, |_| true)
    }

    /// What a Use said with `words` makes of the list: the one installed
    /// model they name; else, when only models to install fit, the list
    /// narrowed to them; else "no model has that name".
    fn use_named(&self, words: &str) -> Input {
        match self.named_installed(words).as_slice() {
            [one] => Input::Action(format!("use-{one}")),
            [_, ..] => Input::Action(SEVERAL_INSTALLED.into()),
            [] if !self
                .named_among(words, &(0..self.available.len()).collect::<Vec<_>>())
                .is_empty() =>
            {
                Input::Action(format!("{NOT_INSTALLED}{words}"))
            }
            [] => Input::Action(NONE_FITS.into()),
        }
    }

    async fn use_installed(&mut self, i: usize) -> Result<Next, String> {
        let lang = self.lang;
        let r = self
            .installed
            .get(i)
            .cloned()
            .ok_or_else(|| tr!(lang, models_list::CHOOSE))?;
        if r.roles.contains(&Role::InUse) {
            return Err(tr!(lang, models_list::ALREADY_IN_USE, model = r.name));
        }
        if !self.host.can_use(r.family) {
            return Err(tr!(
                lang,
                models_list::ALREADY_INSTALLED_ONLY,
                model = r.name
            ));
        }
        match r.family {
            Family::SpeechToText => {
                self.host
                    .use_speech_to_text(&r.id)
                    .await
                    .map_err(|e| e.shown(lang))?;
                log::info!(
                    "models list: {} is the speech-to-text model in use now",
                    r.id
                );
                let line = tr!(lang, models_list::NOW_USED, model = r.name);
                self.notice = Some(line.clone());
                self.said = Some(line);
            }
            _ => match self
                .host
                .use_voice(&r.id)
                .await
                .map_err(|e| e.shown(lang))?
            {
                // Confirmed aloud with the new voice by the app: shown only.
                VoiceUse::Switched { voice } => {
                    self.notice = Some(tr!(
                        lang,
                        models_list::NOW_VOICE,
                        voice = voice,
                        model = r.name
                    ));
                }
                VoiceUse::Already => {
                    return Err(tr!(lang, models_list::ALREADY_IN_USE, model = r.name));
                }
                // The install card takes the stage.
                VoiceUse::InstallRequested => {
                    return Ok(Next::Done(json!({"install_requested": r.id})));
                }
                VoiceUse::Choose => {
                    return Ok(Next::Done(json!({
                        "choosing_voice_for": r.id,
                        "private": {"start": {
                            "workflow": "choose_voice_for_model",
                            "args": {"model": r.id},
                        }},
                    })));
                }
            },
        }
        self.query = None;
        self.reload().await?;
        Ok(Next::Show)
    }

    /// The model pressed Use on speech-to-text model `i`: the "use it"
    /// card, which the user confirms (model choices are the user's).
    async fn request_use(&self, i: usize) -> Result<Next, String> {
        let lang = self.lang;
        let r = self
            .installed
            .get(i)
            .filter(|r| self.usable(r))
            .cloned()
            .ok_or_else(|| tr!(lang, models_list::CHOOSE))?;
        self.host
            .request_use(&r.id)
            .await
            .map_err(|e| e.shown(lang))?;
        log::info!(
            "models list: the model asked to use {}: a card for the user",
            r.id
        );
        Ok(Next::Done(json!({"use_requested": r.id, "name": r.name})))
    }

    /// Shows only what `query` fits, if anything does.
    fn narrow(&mut self, query: Option<String>) {
        self.query = query.filter(|q| self.available.iter().any(|r| self.names(q, r)));
    }

    /// `words` name model `r`: as written ([`fits`]), or as speech to text
    /// spells it ([`intent::model_name_cost`]).
    fn names(&self, words: &str, r: &Row) -> bool {
        fits(words, &r.name, &r.id)
            || intent::model_name_cost(self.lang, words, &r.name, &r.id).is_some()
    }

    /// The installable models `words` name, among `among`: those it fits as
    /// written; else those it fits as heard, the closest only.
    fn named_among(&self, words: &str, among: &[usize]) -> Vec<usize> {
        closest(&self.available, words, self.lang, |i| {
            among.contains(&i) && installable(self.available[i].family)
        })
    }

    /// What a model named by `words` makes of the list, as a click would:
    /// its Install when one fits (the ones shown first, then every one), the
    /// list narrowed to them when several do; "already installed" when only
    /// installed models fit; the list's own "no model has that name" when
    /// none does.
    fn install_named(&self, words: &str) -> Input {
        let shown = self.shown();
        let mut found = self.named_among(words, &shown);
        if found.is_empty() {
            found = self.named_among(words, &(0..self.available.len()).collect::<Vec<_>>());
        }
        Input::Action(match found.as_slice() {
            [] => {
                let have = self.named_installed(words);
                if have.is_empty() {
                    NONE_FITS.to_string()
                } else {
                    let ids: Vec<String> = have.iter().map(usize::to_string).collect();
                    format!("{INSTALLED}{}", ids.join(","))
                }
            }
            [one] => format!("install-{one}"),
            _ => format!("query:{words}"),
        })
    }

    /// The available models shown, by index, in order: what spoken
    /// ordinals count.
    fn shown(&self) -> Vec<usize> {
        (0..self.available.len())
            .filter(|&i| {
                let r = &self.available[i];
                self.query.as_deref().is_none_or(|q| self.names(q, r))
            })
            .collect()
    }

    fn family_label(&self, f: Family) -> String {
        let lang = self.lang;
        match f {
            Family::Voice => tr!(lang, models_list::FAMILY_VOICE),
            Family::SpeechToText => tr!(lang, models_list::FAMILY_SPEECH_TO_TEXT),
            Family::Language => tr!(lang, models_list::FAMILY_LANGUAGE),
            Family::Cleaner => tr!(lang, models_list::FAMILY_CLEANER),
            Family::VoiceDetector => tr!(lang, models_list::FAMILY_VOICE_DETECTOR),
        }
    }

    fn title(&self) -> String {
        let lang = self.lang;
        match self.family {
            None => tr!(lang, models_list::TITLE_ALL),
            Some(Family::Voice) => tr!(lang, models_list::TITLE_VOICE),
            Some(Family::SpeechToText) => tr!(lang, models_list::TITLE_SPEECH_TO_TEXT),
            Some(Family::Language) => tr!(lang, models_list::TITLE_LANGUAGE),
            Some(Family::Cleaner) => tr!(lang, models_list::TITLE_CLEANER),
            Some(Family::VoiceDetector) => tr!(lang, models_list::TITLE_VOICE_DETECTOR),
        }
    }

    /// The muted facts of a line: the family (when every family is
    /// listed), what a voice model does, the licence, the size, loaded.
    fn meta(&self, r: &Row) -> String {
        let lang = self.lang;
        let mut parts = Vec::new();
        if self.family.is_none() {
            parts.push(self.family_label(r.family));
        }
        match r.clones {
            Some(true) => parts.push(tr!(lang, models_list::CLONES)),
            Some(false) => parts.push(tr!(lang, models_list::PRESETS)),
            None => {}
        }
        if !r.licence.is_empty() {
            parts.push(r.licence.clone());
        }
        if r.bytes > 0 {
            parts.push(known::size(r.bytes, lang));
        }
        if r.too_large.is_some() {
            parts.push(tr!(lang, models_list::TOO_LARGE_TAG));
        }
        if r.loaded {
            parts.push(tr!(lang, models_list::LOADED));
        }
        parts.join(" · ")
    }

    /// "Too large for this computer: needs about 3.3 GB, 2.1 GB available
    /// (16 GB in all)."
    fn warning(&self, r: &Row) -> Option<String> {
        let lang = self.lang;
        let (need, available, total) = r.too_large?;
        let size = |b: u64| known::size(b, lang);
        Some(match (available, total) {
            (Some(a), Some(t)) => tr!(
                lang,
                models_list::TOO_LARGE,
                need = size(need),
                available = size(a),
                total = size(t)
            ),
            (None, Some(t)) => tr!(
                lang,
                models_list::TOO_LARGE_TOTAL,
                need = size(need),
                total = size(t)
            ),
            (Some(a), None) => tr!(
                lang,
                models_list::TOO_LARGE_AVAILABLE,
                need = size(need),
                available = size(a)
            ),
            (None, None) => tr!(lang, models_list::TOO_LARGE_TAG),
        })
    }

    /// The words of a caution declared on the model.
    fn caution(&self, c: cs_engine::stt::SttCaution) -> String {
        match c {
            cs_engine::stt::SttCaution::MayAnswer => {
                tr!(self.lang, models_list::CAUTION_MAY_ANSWER)
            }
        }
    }

    /// An item's line: its facts, then the size warning when it does not
    /// fit and the cautions its entry declares (a subtitle: shown in full,
    /// never cut).
    fn item(&self, id: String, r: &Row) -> Value {
        let mut item = json!({
            "id": id,
            "title": r.name.chars().take(200).collect::<String>(),
            "meta": self.meta(r),
        });
        let lines: Vec<String> = self
            .warning(r)
            .into_iter()
            .chain(r.cautions.iter().map(|&c| self.caution(c)))
            .collect();
        if !lines.is_empty() {
            item["subtitle"] = lines.join(" ").into();
        }
        item
    }

    fn group_title(&self, fit: LanguageFit, n: usize) -> String {
        let lang = self.lang;
        let language =
            super::language_name_mid(lang, &self.language).unwrap_or_else(|| self.language.clone());
        match fit {
            LanguageFit::MadeFor => trn!(lang, models_list::MADE_FOR, n, language = language),
            LanguageFit::General => trn!(lang, models_list::GENERAL, n),
            LanguageFit::Other => trn!(lang, models_list::OTHER_LANGUAGES, n, language = language),
        }
    }

    /// The installed models (`act-installed`: their Use actions reach the
    /// workflow as `use-<n>`, `n` the model's index).
    fn installed_list(&self) -> Node {
        let lang = self.lang;
        let items: Vec<Value> = self
            .installed
            .iter()
            .take(100)
            .enumerate()
            .map(|(i, r)| {
                let mut item = self.item(i.to_string(), r);
                mark_item(&mut item, &r.roles);
                if self.usable(r) {
                    let label: String = tr!(lang, models_list::USE, model = r.name)
                        // The page's limit for an action's label.
                        .chars()
                        .take(60)
                        .collect();
                    item["actions"] = json!([{
                        "id": "use",
                        "label": label,
                        "icon": "check",
                        "tone": "secondary",
                    }]);
                }
                item
            })
            .collect();
        // Not compact: the in-use mark needs the room (a few lines only).
        // Its labels are catalogue data: given to the model with the ids.
        Node::trusted("act-installed", "list")
            .labels_to_model()
            .prop("items", items)
            .prop("empty", tr!(self.lang, models_list::NOTHING_INSTALLED))
    }

    /// One group of the available models (`act-…`: its Install actions
    /// reach the workflow as `install-<n>`, `n` the model's index).
    fn available_list(&self, id: &str, shown: &[usize]) -> Node {
        let lang = self.lang;
        let items: Vec<Value> = shown
            .iter()
            .take(100)
            .map(|&i| {
                let r = &self.available[i];
                let mut item = self.item(i.to_string(), r);
                if installable(r.family) {
                    let label: String = if r.too_large.is_some() {
                        tr!(lang, models_list::INSTALL_TOO_LARGE)
                    } else {
                        tr!(lang, models_list::INSTALL, model = r.name)
                    }
                    // The page's limit for an action's label.
                    .chars()
                    .take(60)
                    .collect();
                    item["actions"] = json!([{
                        "id": "install",
                        "label": label,
                        "icon": "download",
                        "tone": if r.too_large.is_some() { "secondary" } else { "primary" },
                    }]);
                }
                item
            })
            .collect();
        // Not compact: a size warning is a line of its own. Its labels are
        // catalogue data (a model's name): given to the model with the ids.
        Node::trusted(id, "list")
            .labels_to_model()
            .prop("items", items)
            .prop("empty", tr!(lang, models_list::NOTHING_AVAILABLE))
    }

    async fn install(&mut self, i: usize) -> Result<Next, String> {
        let r = self
            .available
            .get(i)
            .filter(|r| installable(r.family))
            .cloned()
            .ok_or_else(|| tr!(self.lang, models_list::CHOOSE))?;
        self.host
            .request_install(&r.id)
            .await
            .map_err(|e| e.shown(self.lang))?;
        // The install card takes the stage from here.
        Ok(Next::Done(
            json!({"install_requested": r.id, "name": r.name}),
        ))
    }
}

/// The name in what follows the verb: "the model", "the" before it,
/// "model", "please" after it, off.
fn model_words(lex: &cs_lang::Lexicon, rest: String) -> String {
    let rest = lex
        .strip_start(w::MODEL_WORD, &rest)
        .filter(|r| !r.is_empty())
        .unwrap_or(rest);
    lex.strip_end(w::MODEL_AFTER, &rest)
        .filter(|r| !r.is_empty())
        .unwrap_or(rest)
}

#[async_trait]
impl Workflow for ModelsList {
    fn step(&self) -> Step {
        let lang = self.lang;
        let mut options = Vec::new();
        if self.query.is_some() {
            options.push(
                Opt::new("show_all", tr!(lang, models_list::SHOW_ALL))
                    .icon("plus")
                    .said(lang, w::SHOW_ALL),
            );
        }
        options.push(
            Opt::new("close", tr!(lang, models_list::CLOSE))
                .icon("close")
                .said(lang, w::CLOSE),
        );
        let mut s = Step::new(
            "models-list",
            self.title(),
            // Shown, not read: one sentence; a model just made the one in
            // use, said once (a new prompt is said, the same one is not).
            self.said
                .clone()
                .unwrap_or_else(|| tr!(lang, models_list::SAY)),
            Expect::Choice { options },
        );
        s.can_back = false;
        s.notice = self.notice.clone();
        s.body.push(
            Node::trusted("installed-title", "text")
                .prop("text", tr!(lang, models_list::INSTALLED))
                .prop("size", "sm"),
        );
        s.body.push(self.installed_list());
        let shown = self.shown();
        let heading = match &self.query {
            Some(q) => tr!(lang, models_list::AVAILABLE_MATCHING, words = q),
            None => trn!(lang, models_list::AVAILABLE, shown.len()),
        };
        s.body.push(
            Node::trusted("available-title", "text")
                .prop("text", heading)
                .prop("size", "sm"),
        );
        // By the user's language: made for it, general, the others; a
        // heading each when there is more than one group.
        let groups: Vec<(LanguageFit, Vec<usize>)> = [
            LanguageFit::MadeFor,
            LanguageFit::General,
            LanguageFit::Other,
        ]
        .into_iter()
        .map(|g| {
            let v: Vec<usize> = shown
                .iter()
                .copied()
                .filter(|&i| self.available[i].fit == g)
                .collect();
            (g, v)
        })
        .filter(|(_, v)| !v.is_empty())
        .collect();
        if groups.len() <= 1 {
            s.body.push(self.available_list("act-available", &shown));
        } else {
            for (g, v) in &groups {
                let key = match g {
                    LanguageFit::MadeFor => "made-for",
                    LanguageFit::General => "general",
                    LanguageFit::Other => "other",
                };
                s.body.push(
                    Node::trusted(format!("{key}-title"), "text")
                        .prop("text", self.group_title(*g, v.len()))
                        .prop("tone", "muted")
                        .prop("size", "sm"),
                );
                s.body
                    .push(self.available_list(&format!("act-available-{key}"), v));
            }
        }
        if shown
            .iter()
            .any(|&i| !installable(self.available[i].family))
        {
            s.body.push(
                Node::trusted("elsewhere", "text")
                    .prop("text", tr!(lang, models_list::INSTALLED_ELSEWHERE))
                    .prop("tone", "muted")
                    .prop("size", "sm"),
            );
        }
        s
    }

    async fn answer(&mut self, _ctx: &Ctx<'_>, input: Input) -> Result<Next, String> {
        let lang = self.lang;
        match input {
            Input::Choice(c) if c == "close" => Ok(Next::Done(json!({"closed": true}))),
            Input::Choice(c) if c == "show_all" => {
                self.query = None;
                self.notice = None;
                Ok(Next::Show)
            }
            Input::Action(a) if a == NONE_FITS => Err(tr!(lang, models_list::NONE_FITS)),
            Input::Action(a) if a == SEVERAL_INSTALLED => {
                Err(tr!(lang, models_list::SEVERAL_INSTALLED))
            }
            // An Install of a model already installed.
            Input::Action(a) if a.starts_with(INSTALLED) => {
                let rows: Vec<&Row> = a[INSTALLED.len()..]
                    .split(',')
                    .filter_map(|i| i.parse::<usize>().ok())
                    .filter_map(|i| self.installed.get(i))
                    .collect();
                Err(match rows.as_slice() {
                    [r] if r.roles.contains(&Role::InUse) => {
                        tr!(lang, models_list::ALREADY_IN_USE, model = r.name)
                    }
                    [r] if self.usable(r) => {
                        tr!(lang, models_list::ALREADY_INSTALLED, model = r.name)
                    }
                    [r, ..] => tr!(lang, models_list::ALREADY_INSTALLED_ONLY, model = r.name),
                    [] => tr!(lang, models_list::NONE_FITS),
                })
            }
            // A Use of a model to install: the list narrowed to those.
            Input::Action(a) if a.starts_with(NOT_INSTALLED) => {
                let words = a[NOT_INSTALLED.len()..].to_string();
                let found =
                    self.named_among(&words, &(0..self.available.len()).collect::<Vec<_>>());
                let line = match found.as_slice() {
                    [one] => tr!(
                        lang,
                        models_list::NOT_INSTALLED,
                        model = self.available[*one].name
                    ),
                    _ => tr!(lang, models_list::NOT_INSTALLED_SEVERAL),
                };
                self.narrow(Some(words));
                Err(line)
            }
            Input::Action(a) if a.starts_with(REQUEST_USE) => {
                let i = a[REQUEST_USE.len()..]
                    .parse::<usize>()
                    .map_err(|_| tr!(lang, models_list::CHOOSE))?;
                self.request_use(i).await
            }
            Input::Action(a) if a.starts_with("use-") => {
                let i = a["use-".len()..]
                    .parse::<usize>()
                    .map_err(|_| tr!(lang, models_list::CHOOSE))?;
                self.use_installed(i).await
            }
            Input::Action(a) if a.starts_with("install-") => {
                let i = a["install-".len()..]
                    .parse::<usize>()
                    .map_err(|_| tr!(lang, models_list::CHOOSE))?;
                self.install(i).await
            }
            // Several fit what was said: only those are shown.
            Input::Action(a) if a.starts_with("query:") => {
                self.narrow(Some(a["query:".len()..].to_string()));
                self.notice = Some(tr!(lang, models_list::SEVERAL));
                Ok(Next::Show)
            }
            _ => Err(tr!(lang, models_list::CHOOSE)),
        }
    }

    async fn progress(&mut self, _ctx: &Ctx<'_>) -> Next {
        Next::Show
    }

    fn back(&mut self) -> bool {
        false
    }

    async fn cleanup(&mut self, _ctx: &Ctx<'_>) {}

    /// "Install Whisper large", "install the second one", "install para
    /// kit ultra" (names as heard, [`ModelsList::install_named`]), "show
    /// all", "close". The verb said with a name no model has: the list
    /// answers that itself (its verb alone, "je veux", may be a request of
    /// another kind: that goes on).
    fn spoken_answer(&self, step: &Step, said: &str, lang: Lang) -> Option<voice::Spoken> {
        use voice::{Spoken, normalise, ordinal};
        let lex = cs_lang::lexicon(lang);
        let u = normalise(said);
        // "Use Whisper base", "use the second one": the installed models.
        if let Some(rest) = lex.strip_start(w::USE, &u).filter(|r| !r.is_empty()) {
            let words = model_words(&lex, rest);
            if let Some(k) = ordinal(lang, &words, self.installed.len()) {
                return Some(Spoken::Input(Input::Action(format!("use-{k}"))));
            }
            let input = self.use_named(&words);
            // A weak verb ("take", "choose") with no model's name may be a
            // request of another kind: that goes on.
            if matches!(&input, Input::Action(a) if a == NONE_FITS)
                && lex.strip_start(w::USE_VERB, &u).is_none()
            {
                return voice::match_spoken(step, said, lang);
            }
            return Some(Spoken::Input(input));
        }
        if let Some(rest) = lex.strip_start(w::INSTALL, &u).filter(|r| !r.is_empty()) {
            let shown = self.shown();
            let words = model_words(&lex, rest);
            if let Some(k) = ordinal(lang, &words, shown.len()) {
                return Some(Spoken::Input(Input::Action(format!(
                    "install-{}",
                    shown[k]
                ))));
            }
            let input = self.install_named(&words);
            if matches!(&input, Input::Action(a) if a == NONE_FITS)
                && lex.strip_start(w::INSTALL_VERB, &u).is_none()
            {
                return voice::match_spoken(step, said, lang);
            }
            return Some(Spoken::Input(input));
        }
        voice::match_spoken(step, said, lang)
    }

    /// The model's Use of a speech-to-text model is the "use it" card the
    /// user confirms, never the switch itself.
    fn model_press(&self, input: Input) -> Input {
        match input {
            Input::Action(a)
                if a.strip_prefix("use-")
                    .and_then(|n| n.parse::<usize>().ok())
                    .and_then(|n| self.installed.get(n))
                    .is_some_and(|r| r.family == Family::SpeechToText) =>
            {
                Input::Action(format!("{REQUEST_USE}{}", &a["use-".len()..]))
            }
            i => i,
        }
    }

    /// `{model | name: "…"}`: the model named, as said ([`Self::spoken_answer`]);
    /// `{query: "…"}`: the list narrowed to what the words fit.
    fn values_input(&self, values: &Map<String, Value>) -> Option<Input> {
        let s = |k: &str| {
            values
                .get(k)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|x| !x.is_empty())
        };
        if let Some(words) = s("model").or_else(|| s("name")) {
            return Some(self.install_named(words));
        }
        let q = s("query")?;
        Some(Input::Action(
            if self.available.iter().any(|r| self.names(q, r)) {
                format!("query:{q}")
            } else {
                NONE_FITS.to_string()
            },
        ))
    }
}
