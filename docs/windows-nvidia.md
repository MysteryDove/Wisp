# Windows NVIDIA 会议字幕后端选型

## 第一阶段建议

**主语言稳定的会议，优先用 whisper.cpp + Vulkan。** 先试 `whisper-large-v3-turbo-q8` 和贪心解码，指定中文、日文或英文。显存紧张时再试 [Q5 版](../crates/wisp-models/src/catalog.rs)。基线 `311f778` 的 [Windows x64 发布流程](../.github/workflows/release.yml) 已启用 `whisper-vulkan`，保留默认的 `sherpa-cpu`。本地复现发布配置时要带上 `--features whisper-vulkan --config src-tauri/tauri.vulkan.conf.json`。[编译脚本](../crates/wisp-engine-whisper-cpp/build.rs) 使用 Ninja 和 Vulkan SDK，用户机器需要支持 Vulkan 的显卡驱动。

**中、日、英轮流发言时，优先试 SenseVoice INT8 + CPU。** 选 `sense-voice`、自动语言和 Silero VAD。[SenseVoice](https://github.com/QwenAudio/SenseVoice) 覆盖这三种语言，[Wisp 的 Whisper 实时路径](../crates/wisp-engine-whisper-cpp/src/lib.rs) 则会锁定首次成功识别的语言。若要让 Whisper 适应频繁换语，建议增加按语段重新检测的选项。句内混说要单独测。

## 何时换后端

| 方案 | 适用条件和改造成本 |
| --- | --- |
| 原生 CUDA | 如果 Vulkan 在目标 RTX 上出现排队或掉字，先对照测试同模型的 CUDA 版。[whisper.cpp 上游](https://github.com/ggml-org/whisper.cpp#nvidia-gpu-support) 支持 `GGML_CUDA`。Wisp 还需增加编译特性、链接 CUDA 库、分发运行库并验证安装包。 |
| DirectML | 适合试验 sherpa-onnx 模型加速。[单独的构建检查](../.github/workflows/windows-gpu.yml) 使用 `--no-default-features --features sherpa-gpu`，与默认 CPU 构建互斥。[微软](https://onnxruntime.ai/docs/execution-providers/DirectML-ExecutionProvider.html) 继续维护 DirectML，新功能转向 WinML。 |
| 本地 CUDA 服务 | 已部署 [faster-whisper](https://github.com/SYSTRAN/faster-whisper#gpu) 时，可通过 [Speaches](https://github.com/speaches-ai/speaches/blob/master/docs/usage/speech-to-text.md) 试用 Wisp 的 OpenAI 兼容自定义端点，基址填 `http://127.0.0.1:8000/v1`，模型填服务端 ID。单独管理服务和匹配的 CUDA 12、cuBLAS、cuDNN 9。 |

不同机器的结果有分歧。[RTX 4070 笔记本用户](https://github.com/ggml-org/whisper.cpp/issues/3077) 报告 CUDA 略快，[另一位 Windows 用户](https://github.com/ggml-org/whisper.cpp/issues/3205) 用小模型测得 Vulkan 更快。两项都未测 Wisp 浮窗的端到端延迟。

## 首字、定稿和说话人

- 本地 [会话调度](../crates/wisp-pipeline/src/session.rs) 初始每 500 毫秒尝试一次草稿解码，随后在 300–1500 毫秒间调整。首字上屏还要加上排队、推理和渲染时间。
- OpenRouter 和上述本地 HTTP 服务走批量转写时，等 VAD 断句或停止录音后再提交音频。长句会延后上屏。用 [FinalOnly](../crates/wisp-pipeline/src/segmenter.rs) 防止重复上传草稿。
- 安装说话人模型包并启用实时分人。本地双轨会议中麦克风单独标记为本人，远端从 A 开始。单轨仍对该轨分人。[本地聚类](../crates/wisp-engine-sherpa/src/live_diarize.rs) 对已有说话人的短回应倾向复用标签，默认新增说话人门槛为 1.5 秒。[实时转写](../crates/wisp-pipeline/src/transcriber.rs) 每个定稿语段至多分配一个人，抢话和同段换人可能误标。会后用会话内的稳定 ID 映射姓名，避免直接拼接多次云端请求各自返回的 A/B/C。

## Windows 实机验收

1. 固定驱动、电源模式和同一份经授权的 30 分钟双轨录音。覆盖 A→B→C→A、短回应、抢话、长句和三语切换。通过 ggml 日志和显存占用核实实际使用的 GPU，特别留意双显卡笔记本。
2. 分开记录冷启动和预热结果。对比 Vulkan 与 CUDA 时固定模型、量化、解码策略、VAD 和分人配置。记录开口到浮窗首字、说完到带人名或编号的定稿两项延迟的 P50/P95，以及峰值显存、最大积压和漏句数。
3. 中文、日文统计字错率，英文统计词错率，另核对说话人归属和回场标签。检查停止时最后一句只落盘一次，重启恢复后 Markdown 的时间戳与人名仍对应原句。

以上是选型与测试方案，尚未在目标 Windows NVIDIA 硬件上实测。
