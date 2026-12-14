# speech.cpp recognition models (downloadable, not shipped)

VRCT-VOX does not ship these models. The download catalog
(`native/ops/data/speechcpp_asr.json`) offers every file that
speech.cpp's own catalog lists for the names below. A file is fetched only
after the user reads the review dialog (provider, license links, exact size,
destination) and agrees. The file comes straight from the pinned Hugging Face
revision to the user's PC and is checked against its size and SHA-256.
VRCT-VOX does not redistribute, modify or host any of them.

The files, sizes and SHA-256 are speech.cpp 0.18.1's (the same as 0.11.0's
for the names offered before) (`speech models --json`, copied by
`tools/speechcpp_models.py` into `native/ops/data/speechcpp_models.json`). The
revisions of those names are those of 0.11.0 and 0.11.2: 0.11.4 moved every
name but `parakeet-tdt-0.6b-v3` to a revision that changes only the model card,
0.15.0 and 0.16.0 name the same revisions as 0.11.4, and the tool keeps a pinned revision
while the name's files stay the same. This ledger records
the license review, made on 2026-11-16 against the pinned revisions and the
upstream model cards. `parakeet-tdt_ctc-0.6b-ja-dialogue`, which speech.cpp
0.11.4 added, was reviewed on 2026-12-04 at the revision 0.11.4 names, and
`cohere-transcribe-2.0` and `cohere-transcribe-2.0-nano`, which 0.13.0 added,
on 2026-12-09 at the revisions 0.15.0 names.

Kanaria v1.0 was reviewed on 2026-12-14 at the revision in speech.cpp 0.18.0.
Parakeet Inc. fine-tuned Reazon Human Interaction Lab's ReazonSpeech k2 v2
and exported it to ONNX. One encoder branch uses ModernBERT-Ja-70M
(Copyright (c) 2025 SB Intuitions). sakasegawa converted the model to GGUF
and quantized it. The review links to the model card, Apache-2.0 license,
NOTICE and MIT license for ModernBERT at the pinned revision. ReazonSpeech
v2 keeps its earlier revision because none of its five files changed.

| speech.cpp name | Upstream model (revision converted) | GGUF repository @ pinned revision | License | Files |
|---|---|---|---|---|
| `qwen3-asr-0.6b` | [Qwen/Qwen3-ASR-0.6B](https://huggingface.co/Qwen/Qwen3-ASR-0.6B) @ `5eb144179a02acc5e5ba31e748d22b0cf3e303b0` | [sakasegawa/Qwen3-ASR-0.6B-GGUF](https://huggingface.co/sakasegawa/Qwen3-ASR-0.6B-GGUF/tree/ee78f8709547f39bea3b924a16c72403826cac92) @ `ee78f8709547f39bea3b924a16c72403826cac92` | Apache-2.0 | Q8_0 (default), Q6_K, Q5_K, Q4_K |
| `qwen3-asr-1.7b` | [Qwen/Qwen3-ASR-1.7B](https://huggingface.co/Qwen/Qwen3-ASR-1.7B) @ `7278e1e70fe206f11671096ffdd38061171dd6e5` | [sakasegawa/Qwen3-ASR-1.7B-GGUF](https://huggingface.co/sakasegawa/Qwen3-ASR-1.7B-GGUF/tree/81e2423d24073cdeeccb5951df16accc89e075a2) @ `81e2423d24073cdeeccb5951df16accc89e075a2` | Apache-2.0 | Q8_0 (default), Q6_K, Q5_K, Q4_K |
| `reazonspeech-v2` | [reazon-research/reazonspeech-nemo-v2](https://huggingface.co/reazon-research/reazonspeech-nemo-v2) @ `33693408be76b7cba9fd4a7546a0a8772430211b` | [sakasegawa/reazonspeech-nemo-v2-GGUF](https://huggingface.co/sakasegawa/reazonspeech-nemo-v2-GGUF/tree/ed04d9ee2cd156414982a7c0f6123c6fd1093904) @ `ed04d9ee2cd156414982a7c0f6123c6fd1093904` | Apache-2.0 | Q8_0 (default), F16, Q6_K, Q5_K, Q4_K |
| `kanaria-v1.0` | [Parakeet-Inc/kanaria](https://huggingface.co/Parakeet-Inc/kanaria/tree/fcacf1edea2ba8d3446a0bf5968a8c6e721dca7d) @ `fcacf1edea2ba8d3446a0bf5968a8c6e721dca7d` | [sakasegawa/kanaria-GGUF](https://huggingface.co/sakasegawa/kanaria-GGUF/tree/289f179332124d1f0ef3d0288c2fd04e91ab718f) @ `289f179332124d1f0ef3d0288c2fd04e91ab718f` | Apache-2.0, MIT (ModernBERT) | Q8_0 (default), F16, Q6_K, Q5_K, Q4_K |
| `parakeet-tdt_ctc-0.6b-ja` | [nvidia/parakeet-tdt_ctc-0.6b-ja](https://huggingface.co/nvidia/parakeet-tdt_ctc-0.6b-ja) @ `44edb27eea9317daf89333e75eb830db4b1cc298` | [sakasegawa/parakeet-tdt_ctc-0.6b-ja-GGUF](https://huggingface.co/sakasegawa/parakeet-tdt_ctc-0.6b-ja-GGUF/tree/f7cb5387e1e76385456b7a792054565ecf177417) @ `f7cb5387e1e76385456b7a792054565ecf177417` | CC BY 4.0 | Q8_0 (default), F16, Q6_K, Q5_K, Q4_K |
| `parakeet-tdt_ctc-0.6b-ja-dialogue` | [dena-ai/parakeet-tdt_ctc-0.6b-ja-dialogue](https://huggingface.co/dena-ai/parakeet-tdt_ctc-0.6b-ja-dialogue) @ `839ce2508439c6865394a18f0e0899eec925fe3d`, fine-tuned from `nvidia/parakeet-tdt_ctc-0.6b-ja` | [sakasegawa/parakeet-tdt_ctc-0.6b-ja-dialogue-GGUF](https://huggingface.co/sakasegawa/parakeet-tdt_ctc-0.6b-ja-dialogue-GGUF/tree/e61a8410766c464040e5c03bdafa75e39f885548) @ `e61a8410766c464040e5c03bdafa75e39f885548` | CC BY 4.0 | Q8_0 (default), F16, Q6_K, Q5_K, Q4_K |
| `parakeet-tdt-0.6b-v3` | [nvidia/parakeet-tdt-0.6b-v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3) @ `541d1f99c6b0c3cd0b11a95167540bb8edefd82b` | [sakasegawa/parakeet-tdt-0.6b-v3-GGUF](https://huggingface.co/sakasegawa/parakeet-tdt-0.6b-v3-GGUF/tree/b7ed82dbfba6e63da0ef9cf5104f5fc67da44414) @ `b7ed82dbfba6e63da0ef9cf5104f5fc67da44414` | CC BY 4.0 | F16 (default), Q8_0, Q6_K, Q5_K, Q4_K |
| `haas-ja-v1.0` | [third-intelligence/Haas-ja-v1.0](https://huggingface.co/third-intelligence/Haas-ja-v1.0) @ `660728d39019e5e065046154beca44ac9a66a540` | [sakasegawa/Haas-ja-v1.0-GGUF](https://huggingface.co/sakasegawa/Haas-ja-v1.0-GGUF/tree/6b965d5007ba780585de51549d57a8c1c0d67c7e) @ `6b965d5007ba780585de51549d57a8c1c0d67c7e` | Apache-2.0 | Q8_0 (default), F16, Q6_K, Q5_K, Q4_K |
| `nemotron-3.5-transcribe` | [nvidia/NVIDIA-Nemotron-3.5-Transcribe-30B-A4B](https://huggingface.co/nvidia/NVIDIA-Nemotron-3.5-Transcribe-30B-A4B) @ `ef905575a106fdad904f3b0ce661dccad654607d` | [sakasegawa/NVIDIA-Nemotron-3.5-Transcribe-30B-A4B-GGUF](https://huggingface.co/sakasegawa/NVIDIA-Nemotron-3.5-Transcribe-30B-A4B-GGUF/tree/55d289085ed6b1acd1cfd2e6cf279fdeb32fee5f) @ `55d289085ed6b1acd1cfd2e6cf279fdeb32fee5f` | OpenMDW-1.1 | IQ4_NL (default), F16, Q8_0 |
| `cohere-transcribe-2.0` | [CohereLabs/cohere-transcribe-2.0](https://huggingface.co/CohereLabs/cohere-transcribe-2.0) @ `48365bd792a8542f8a833ee468c261106a9dc80d` | [sakasegawa/cohere-transcribe-2.0-GGUF](https://huggingface.co/sakasegawa/cohere-transcribe-2.0-GGUF/tree/2216e3e003943341daeebb0bdcd82cf9f749c188) @ `2216e3e003943341daeebb0bdcd82cf9f749c188` | Apache-2.0 | Q8_0 (default), F16, Q6_K, Q5_K, Q4_K |
| `cohere-transcribe-2.0-nano` | [CohereLabs/cohere-transcribe-2.0-nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano) @ `5c711e69110b7a9759876fe2e1ad4d831ab7bdc8` | [sakasegawa/cohere-transcribe-2.0-nano-GGUF](https://huggingface.co/sakasegawa/cohere-transcribe-2.0-nano-GGUF/tree/4155e4a616703c5ca9c62e75b3fb73c12abaaecf) @ `4155e4a616703c5ca9c62e75b3fb73c12abaaecf` | Apache-2.0 | Q8_0 (default), F16, Q6_K, Q5_K, Q4_K |

## What was checked

- The license of every GGUF repository at its pinned revision (model card
  metadata and text) and of its upstream model. They agree for all eleven offers. None
  is gated, needs a login or accepting terms on Hugging Face, or limits
  commercial use.
- Apache-2.0 (Qwen3-ASR, ReazonSpeech, Kanaria, Haas-ja, Cohere Transcribe 2.0 and its
  Nano). Redistribution would need the license and notices to go with the
  files. VRCT-VOX does not redistribute, and the review dialog links the model
  card and the license (Kanaria, Haas-ja and Cohere: the `LICENSE` file in the
  repository). Cohere's cards add no use policy to the license.
- CC BY 4.0 (the three Parakeet models). Sharing the model needs credit to
  NVIDIA, a link to the license and a note of changes. Parakeet ja dialogue is
  DeNA's fine-tune of Parakeet ja under the same license, so sharing it needs
  credit to DeNA and NVIDIA. VRCT-VOX does not share the model. The review
  dialog links the license and tells the user what sharing the model needs. The
  license puts no condition on the recognized text. DeNA's card also asks that
  the model not be used in ways that break the law or the rights of others.
- OpenMDW-1.1 (Nemotron 3.5 Transcribe). The same agreement as Nemotron 3
  Diarization, read on 2026-11-13 (`docs/internals/licensing.md`, "話者分離モデル").
  It allows use without limits. Distribution must carry the agreement and the
  notices, and it puts no limit or duty on outputs. The repository holds the
  agreement with NVIDIA's copyright notice as `LICENSE`, and the dialog links it.
- Training data. ReazonSpeech v2 and Parakeet ja (its card lists the dataset)
  are trained on the ReazonSpeech corpus, which has terms of its own ("other" on
  Hugging Face). VRCT-VOX neither offers nor downloads the corpus. The model
  cards state Apache-2.0 and CC BY 4.0 for the models and add no conditions
  from the corpus. Parakeet ja dialogue starts from Parakeet ja's weights and
  adds Common Voice v27 (CC0 1.0), FLEURS, DEMAND and MUSAN (CC BY 4.0) and
  speech made with Irodori-TTS v4.1 Small (MIT), as its card lists; VRCT-VOX
  offers or downloads none of them.

## Left out

The snapshot includes `klab-asr-v1.0`, but the app does not offer it.
The [upstream model card](https://huggingface.co/TUT-SLP-lab/KLab-ASR-v1.0/blob/6091f0c81019a09062e80c9940a5fc718e31b4df/README.md)
specifies non-commercial research. It is unclear whether that covers
ordinary conversation (reviewed on 2026-12-14).

speech.cpp 0.11.4 also
lists `haas-ja-v1.0-dialogue`, `nemotron-3.5-asr-streaming-0.6b-ja-dialogue`
and `nemotron-3.5-asr-streaming-0.6b`. They are not offered: the decision of
2026-12-04 (PR #1800) chose Parakeet ja dialogue alone, from accuracy, not
from licenses, and this ledger does not review them. Nor does it review
`haru-122b-preview`, the dialogue model that speech.cpp 0.12.0 added, which
the app does not use (ADR-018). Nemotron 3.5 Transcribe
is offered although its smallest file is 19.00 GB (18,997,225,856 bytes) and
it needs memory to match. Its notice says so before consent, and it is never
chosen by default.

# speech.cpp speech synthesis models (downloadable, not shipped)

The same terms apply: VRCT-VOX does not ship, redistribute, modify or host
these files. They are pinned by hand in the model download catalog
(`native/model-catalog/src/entries.rs`), to the file speech.cpp
0.10.0, 0.11.0, 0.11.2, 0.11.4, 0.15.0, 0.16.0, 0.18.0 and 0.18.1 fetch for each name (the revisions, sizes and SHA-256
are unchanged since each model was added). The review was made on 2026-11-16 against the pinned revisions;
the details are in `docs/internals/licensing.md`
("Additional speech.cpp TTS models"). `irodori-tts-v5`, which speech.cpp 0.15.0
added, was reviewed on 2026-12-09 at the revision 0.15.0 names ("Cohere
Transcribe 2.0 and Irodori-TTS v5" in the same file), and `irodori-tts-v5-mf`,
which 0.16.0 added, on 2026-12-11 at the revision 0.16.0 names ("Irodori-TTS v5
Small MF").

| speech.cpp name | GGUF repository @ pinned revision | License | Files offered |
|---|---|---|---|
| `irodori-tts-mf` | [sakasegawa/Irodori-TTS-v4.1-Small-MF-GGUF](https://huggingface.co/sakasegawa/Irodori-TTS-v4.1-Small-MF-GGUF/tree/9db7da1bec3d1069ef8e29732e0497be60c7b047) @ `9db7da1bec3d1069ef8e29732e0497be60c7b047` | MIT (model, codec) + Apache-2.0 (codec base) | F16 (default), Q8_0 |
| `irodori-tts` | [sakasegawa/Irodori-TTS-v4.1-Small-GGUF](https://huggingface.co/sakasegawa/Irodori-TTS-v4.1-Small-GGUF/tree/66fe2cde1973fd44e7202fbe36df722103958188) @ `66fe2cde1973fd44e7202fbe36df722103958188` | MIT (model, codec) + Apache-2.0 (codec base) | F16 (default) |
| `irodori-tts-large` | [sakasegawa/Irodori-TTS-v4-Large-GGUF](https://huggingface.co/sakasegawa/Irodori-TTS-v4-Large-GGUF/tree/79cae5947a97e941c62912749e1387c8b35ec16b) @ `79cae5947a97e941c62912749e1387c8b35ec16b` | Gemma Terms of Use, with the Gemma Prohibited Use Policy + MIT + Apache-2.0 | Q8_0 (default) |
| `irodori-tts-v5` | [sakasegawa/Irodori-TTS-v5-Small-GGUF](https://huggingface.co/sakasegawa/Irodori-TTS-v5-Small-GGUF/tree/2ee8d8a2446038ea34ef09d55f5c0ad51251af33) @ `2ee8d8a2446038ea34ef09d55f5c0ad51251af33`, converted from [Aratako/Irodori-TTS-v5-Small](https://huggingface.co/Aratako/Irodori-TTS-v5-Small) | MIT (model, codec) + Apache-2.0 (codec base) | Q8_0 (default) |
| `irodori-tts-v5-mf` | [sakasegawa/Irodori-TTS-v5-Small-MF-GGUF](https://huggingface.co/sakasegawa/Irodori-TTS-v5-Small-MF-GGUF/tree/6b7f6db8ff613a2c176af66abca74abef3164246) @ `6b7f6db8ff613a2c176af66abca74abef3164246`, converted from [Aratako/Irodori-TTS-v5-Small-MF](https://huggingface.co/Aratako/Irodori-TTS-v5-Small-MF) @ `add78d8687cf8b99808ca79adf2212e1c3ee2aa6` | MIT (model, codec) + Apache-2.0 (codec base) | Q8_0 (default) |
| `qwen3-tts-0.6b` | [sakasegawa/Qwen3-TTS-12Hz-0.6B-CustomVoice-GGUF](https://huggingface.co/sakasegawa/Qwen3-TTS-12Hz-0.6B-CustomVoice-GGUF/tree/fd9df9364613a92a86b4137074bc281204823033) @ `fd9df9364613a92a86b4137074bc281204823033` | Apache-2.0 | Q8_0 (default), Q5_K |
| `qwen3-tts-1.7b` | [sakasegawa/Qwen3-TTS-12Hz-1.7B-CustomVoice-GGUF](https://huggingface.co/sakasegawa/Qwen3-TTS-12Hz-1.7B-CustomVoice-GGUF/tree/a72e6c6575d67652488cdffc1c863215a9899978) @ `a72e6c6575d67652488cdffc1c863215a9899978` | Apache-2.0 | Q8_0 (default) |

None is gated or needs a login. Irodori-TTS v4 Large derives its text encoder
from Google's `t5gemma-2-1b-1b`, so the Gemma Terms of Use apply. They do not
separate commercial from other use and allow redistribution with conditions
(a copy of the terms, the use restrictions passed on, a note of changes and the
"Gemma is provided under and subject to the Gemma Terms of Use" notice).
VRCT-VOX does not redistribute; the review dialog names the terms and links
`GEMMA_TERMS_OF_USE.md`, `GEMMA_PROHIBITED_USE_POLICY.md`, `LICENSE-MIT` and
`LICENSE-APACHE-2.0` one by one, and the model is never the default pick. The
Irodori-TTS model cards, v5's included, also prohibit imitating a voice without
consent and misleading synthetic speech. Irodori-TTS v5 is not under the Gemma
Terms of Use: its encoders start from `sbintuitions/modernbert-ja-310m` (MIT),
and the Gemma 4 model that rewrote its training captions is Apache-2.0.

## Left out: drama-3

`drama-3` ([sakasegawa/drama-3-GGUF](https://huggingface.co/sakasegawa/drama-3-GGUF/tree/9a01354d04ab6eb521bc9cdfc56ab6824c474af2))
is under the Fish Audio Community License 1.0. Commercial use is licensed only
while annual revenue is under USD 500,000; whoever makes speech generation
available to third parties must bind them by enforceable terms; and a product
using it must show "Built with Fish Audio". Who would carry these duties if
VRCT-VOX offered the download is the maintainer's decision, not this review's.
Its smallest file is 20.79 GB and it needs about 21 GiB of GPU memory.
