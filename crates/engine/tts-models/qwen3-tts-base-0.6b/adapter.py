"""Qwen3-TTS 12Hz 0.6B Base (Alibaba Qwen) through qwen-tts 0.1.1: zero-shot
voice cloning from a reference and its transcript (ICL mode).

No official MPS support upstream; users report it works on Apple Silicon
with bfloat16 (upstream issue #69), which this adapter uses, with float32 on
the CPU. `non_streaming_mode=True`: with the default, the speaking rate
drifts faster over long generations (upstream PR #362). A voice profile is
the clone prompt (reference codes, speaker embedding, transcript) saved
with torch.save.
"""

LANGUAGES = {
    "zh": "Chinese",
    "en": "English",
    "ja": "Japanese",
    "ko": "Korean",
    "de": "German",
    "fr": "French",
    "ru": "Russian",
    "pt": "Portuguese",
    "es": "Spanish",
    "it": "Italian",
}

_model = None
_device = None


def load(model_dir, device):
    global _model, _device
    import torch
    from qwen_tts import Qwen3TTSModel

    if device == "mps" and not torch.backends.mps.is_available():
        raise RuntimeError("MPS is not available")
    dtype = torch.float32 if device == "cpu" else torch.bfloat16
    _model = Qwen3TTSModel.from_pretrained(model_dir, device_map=device, dtype=dtype)
    _device = device
    return {"dtype": str(dtype).replace("torch.", ""), "torch": torch.__version__}


def create_voice(ref_audio, ref_text, language, output):
    import soundfile as sf
    import torch

    ref_text = (ref_text or "").strip()
    items = _model.create_voice_clone_prompt(
        ref_audio=ref_audio,
        ref_text=ref_text or None,
        x_vector_only_mode=not ref_text,
    )
    it = items[0]
    torch.save(
        {
            "ref_code": None if it.ref_code is None else it.ref_code.detach().cpu(),
            "ref_spk_embedding": it.ref_spk_embedding.detach().cpu(),
            "x_vector_only_mode": bool(it.x_vector_only_mode),
            "icl_mode": bool(it.icl_mode),
            "ref_text": it.ref_text or "",
        },
        output,
    )
    return {"ref_text": ref_text, "ref_secs": sf.info(ref_audio).duration}


def generate(text, language, profile, preset, speed, **_params):
    import torch
    from qwen_tts import VoiceClonePromptItem

    if preset:
        raise RuntimeError("this Qwen3-TTS variant has no preset voices")
    d = torch.load(profile, map_location="cpu", weights_only=True)
    dev = _model.device
    item = VoiceClonePromptItem(
        ref_code=None if d["ref_code"] is None else d["ref_code"].to(dev),
        ref_spk_embedding=d["ref_spk_embedding"].to(dev),
        x_vector_only_mode=d["x_vector_only_mode"],
        icl_mode=d["icl_mode"],
        ref_text=d["ref_text"] or None,
    )
    wavs, sr = _model.generate_voice_clone(
        text=text,
        language=LANGUAGES.get(language or "", "Auto"),
        voice_clone_prompt=[item],
        non_streaming_mode=True,
    )
    if _device == "mps":
        torch.mps.empty_cache()
    return wavs[0], sr


def unload():
    global _model
    _model = None
