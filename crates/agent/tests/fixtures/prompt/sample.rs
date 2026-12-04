// The prompt of a sample turn (two voices, the stage, a CLI brain, the
// owner, the web through the app's tools, a page shown): sample values
// only, included by `examples/prompt_dump.rs` and by the prompt's own tests
// (the snapshot `en.txt`), never by the shipped library. Not the workflow
// context or the developer line, which the desktop app adds.

/// The sample turn's prompt in `lang`.
pub fn sample_prompt(lang: cs_agent::PromptLanguage) -> String {
    use cs_agent::{BrainBrief, PageBrief, VoiceBrief, WebAccess};
    let voices = [
        VoiceBrief {
            id: "a1f3c9e2".into(),
            name: "Alice".into(),
            language: "fr".into(),
            fast: false,
            available: true,
        },
        VoiceBrief {
            id: "b7d24e10".into(),
            name: "John".into(),
            language: "en".into(),
            fast: true,
            available: false,
        },
    ];
    let mut p = cs_agent::system_prompt_named(lang, "Jarvis", &voices, Some("a1f3c9e2"));
    p.push_str("\n\n");
    p.push_str(&cs_agent::stage_prompt(lang));
    p.push_str(&cs_agent::brain_prompt(
        lang,
        &BrainBrief {
            provider_name: "Claude Code (CLI)".into(),
            model: "haiku".into(),
            model_name: Some("Claude Haiku 5.5".into()),
            effort: Some("high".into()),
            local: false,
            vendor: "Anthropic".into(),
        },
    ));
    p.push_str(&cs_agent::owner_prompt(lang, Some("John"), true, true, true));
    p.push_str(&cs_agent::web_prompt(
        lang,
        &WebAccess::AppTools {
            scope: "Wikipedia (en) only".into(),
        },
        true,
    ));
    p.push_str(&cs_agent::page_prompt(
        lang,
        Some(&PageBrief {
            url: "https://example.org/".into(),
            title: "Example".into(),
            state: Some("ready".into()),
        }),
    ));
    p
}
