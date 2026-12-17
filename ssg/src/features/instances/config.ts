import config from '../../../../shared/comfy.json' with { type: 'json' }

export const { pip, plugins, python, torch } = config
export const defaultServiceURL = `http://127.0.0.1:${config.comfyui.default_port}`
