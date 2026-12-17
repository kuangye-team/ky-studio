# 轻舟 · AI 工作台

[English](README.md) | 简体中文 · [GitHub](https://github.com/kuangye-team/ky-studio) · [版本发布](https://github.com/kuangye-team/ky-studio/releases)

轻舟（Skiff）是一款基于 ComfyUI 的个人创作工作台，支持图像、视频和音频创作。你可以安装桌面应用，也可以自行部署后用浏览器访问。选择修复照片、让画面动起来等任务后，轻舟会列出适用的模型和设置。

![轻舟工作台并排展示图片、视频和音频工具](docs/screenshot/dashboard-zh.webp)

## 创作能力

| 类型 | 可以做什么 |
| --- | --- |
| 图像 | 用文字生成插画，参考已有图片创作，修饰照片或向画面外扩展。 |
| 视频 | 让静态图片动起来，用参考片段引导画面，编辑视频或提升分辨率。 |
| 音频 | 朗读文稿、设计音色、制作音效或创作配乐。 |

图片、视频和音频共用一个「素材库」。想在手机上让插画动起来，打开其中一张插画，轻点「用作视频首帧」，再描述画面里的动作。如果插画是用轻舟生成的，还能从「任务记录」中找回原图和当时的设置。

| 选择图片 | 预览图片 | 图生视频 |
| :---: | :---: | :---: |
| ![手机端素材库中的插画和文档](docs/screenshot/mobile-library-zh.webp) | ![将白鲸插画用作视频首帧的选项](docs/screenshot/mobile-preview-zh.webp) | ![描述白鲸游向弯月的动作](docs/screenshot/mobile-video-zh.webp) |

## 工作原理

轻舟负责准备工作流、跟踪任务进度，ComfyUI 负责运行模型。你可以在本机和远程 GPU 服务器之间切换，继续使用同一个媒体库和同一份任务历史。

```mermaid
flowchart LR
    UI["浏览器或桌面应用"] --> Studio["轻舟工作台"]
    Tools["其他应用"] -->|API| Studio
    Studio <--> Library["媒体库与任务历史"]
    Studio <-->|工作流与生成结果| Engine["选中的 ComfyUI 实例"]
```

账号、媒体文件和任务历史保存在运行轻舟的电脑或服务器上。选择远程 ComfyUI 实例时，轻舟会将提示词和输入文件发送到对应的服务器上处理。

## 开始使用

| 使用方式 | 启动方式 |
| --- | --- |
| macOS 或 Windows 桌面端 | 在 [GitHub 发布页](https://github.com/kuangye-team/ky-studio/releases) 查找 **Ky Studio** 安装包。桌面应用自带工作台服务。 |
| Docker 连接已有的 ComfyUI | 在仓库根目录运行 `docker compose --profile external up --build -d`，默认连接宿主机的 8188 端口。 |
| Docker 内置 ComfyUI | 在配备 NVIDIA 显卡并已安装 NVIDIA Container Toolkit 的 Linux x86-64 主机上运行 `docker compose --profile gpu up --build -d`。 |
| 使用已有的 Docker 镜像 | 将 [deploy/docker/.env.example](deploy/docker/.env.example) 复制为 `deploy/docker/.env`，选好镜像和运行模式后，在 [deploy/docker/](deploy/docker/) 目录运行 `docker compose up -d`。 |

使用 Docker 部署后，打开 <http://127.0.0.1:7860> 并创建工作台账号。新建工作台时，`gpu` 镜像默认让内置 ComfyUI 随工作台自动启动。`external` 镜像连接已有的 ComfyUI 实例。模型文件可以按需补全。

### 全托管安装 ComfyUI

在「创作环境」中点击「添加环境」。如果轻舟先列出了已有环境，点击「其他方式」。选择「全新安装 ComfyUI」，确认安装目录后点击「安装并启动」。轻舟会自动配置 Python，安装 ComfyUI、PyTorch 和常用插件。

| 选择安装方式 | 确认安装目录 |
| :---: | :---: |
| ![添加创作环境时可选择全新安装 ComfyUI、使用已有安装或连接其他环境](docs/screenshot/environment-guide-zh.webp) | ![全新安装 ComfyUI 窗口显示自动配置 Python、安装目录和安装并启动按钮](docs/screenshot/install-comfyui-zh.webp) |

### 模型补全

选好生成模型后，点击「模型文件」旁的「优选」。轻舟会列出缺少的文件。点击文件下方的「去补全」，即可直接下载到实例，或上传已有的模型文件。

| 检查缺少的文件 | 在线下载或手动上传 |
| :---: | :---: |
| ![轻舟列出 Z-Image Base 待补全的三个模型文件](docs/screenshot/model-files-zh.webp) | ![模型补全窗口提供自动选择下载源和手动上传两种方式](docs/screenshot/model-completion-zh.webp) |

## 许可证

轻舟采用 [GNU GPL 许可证](LICENSE)（仅限第 3 版）。第三方组件和[工作流示例](api/resources/)遵循各自的许可证。各模型的使用条款适用于模型权重，也可能对生成内容有要求。
