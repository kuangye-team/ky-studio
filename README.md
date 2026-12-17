# Skiff · AI Workspace

English | [Simplified Chinese](README.zh.md) · [GitHub](https://github.com/kuangye-team/ky-studio) · [Releases](https://github.com/kuangye-team/ky-studio/releases)

Skiff (Ky Studio) is a personal workspace for creating images, video and audio with ComfyUI. Run it on your desktop or host it for access from a browser. Choose a task, such as restoring a photo or animating a scene, and Skiff shows you compatible models and settings.

![Skiff dashboard with image, video and audio tools side by side](docs/screenshot/dashboard-en.webp)

## What you can create

| Medium | Examples |
| --- | --- |
| Images | Illustrate a description, work from reference images, retouch a photo or extend its edges. |
| Video | Animate a still image, guide a scene with reference clips, edit footage or upscale it. |
| Audio | Narrate a script, design a voice, create sound effects or compose a soundtrack. |

Your images, videos and audio share one **Media Library**. To animate an illustration on your phone, open it there, tap **Use as video first frame**, and describe how the scene should move. If you created the image in Skiff, you can find the original and its settings in **Job History**.

| Choose an image | Preview it | Animate it |
| :---: | :---: | :---: |
| ![Illustrations and documents in the mobile library](docs/screenshot/mobile-library-en.webp) | ![Option to use the whale illustration as the first frame](docs/screenshot/mobile-preview-en.webp) | ![Motion prompt for the whale to swim toward the moon](docs/screenshot/mobile-video-en.webp) |

## How it works

Skiff prepares workflows and tracks jobs. ComfyUI runs the models. You can switch between a local computer and a remote GPU server while keeping one library and job history.

```mermaid
flowchart LR
    UI["Browser or desktop app"] --> Studio["Skiff workspace"]
    Tools["Other apps"] -->|API| Studio
    Studio <--> Library["Media and job history"]
    Studio <-->|Workflows and results| Engine["Selected ComfyUI instance"]
```

The computer hosting Skiff stores your account, media and job history. When you choose a remote ComfyUI instance, Skiff sends your prompt and input files to that server for processing.

## Get started

| Where to run Skiff | How to start |
| --- | --- |
| macOS or Windows | Look for the **Ky Studio** installer in [GitHub Releases](https://github.com/kuangye-team/ky-studio/releases). The app runs its own workspace. |
| Docker with an existing ComfyUI instance | Run `docker compose --profile external up --build -d` from the repository root. Skiff connects to port 8188 on the host by default. |
| Docker with ComfyUI included | Run `docker compose --profile gpu up --build -d` on a Linux x86-64 host with an NVIDIA GPU and NVIDIA Container Toolkit. |
| A prebuilt Docker image | Copy [deploy/docker/.env.example](deploy/docker/.env.example) to `deploy/docker/.env`, select the image and profile, then run `docker compose up -d` in [deploy/docker/](deploy/docker/). |

For Docker deployments, open <http://127.0.0.1:7860> and create a workspace account. In a new workspace, the `gpu` image starts the bundled ComfyUI instance automatically when Skiff starts. The `external` image connects to an existing instance. You can add model files as you need them.

### Managed ComfyUI installation

To install ComfyUI on your computer, open **Creation environments** and click **Add Instance**. If Skiff finds an existing installation, click **Other options** first. Choose **Install ComfyUI**, confirm the folder and click **Install and start**. Skiff sets up Python and installs ComfyUI, PyTorch and the plugins for you.

| Choose an installation method | Confirm the installation folder |
| :---: | :---: |
| ![Install ComfyUI alongside options to use an existing folder or connect by address](docs/screenshot/environment-guide-en.webp) | ![ComfyUI setup showing automatic Python configuration, the installation folder and the Install and start button](docs/screenshot/install-comfyui-en.webp) |

### Add missing model files

After choosing a model, click **Best match** next to **Model files**. For each missing file, click **Go to Add missing files** to download it directly to the instance or upload a copy you already have.

| Find missing files | Add missing files |
| :---: | :---: |
| ![Skiff lists three missing files for Z-Image Base](docs/screenshot/model-files-en.webp) | ![Add missing files with automatic download source selection and manual upload](docs/screenshot/model-completion-en.webp) |

## License

Skiff is licensed under [GNU GPL version 3 only](LICENSE). Third-party components and [workflow examples](api/resources/) retain their own licenses. Each model has separate terms for its weights and may also have terms for generated content.
