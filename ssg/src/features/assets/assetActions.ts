const editImage = { mode: 'i2i', operation: 'edit_image', role: 'source_image' } as const
const referenceImage = { mode: 'r2i', operation: 'reference_image', role: 'reference_image' } as const
const firstFrame = { mode: 'i2v', operation: 'first_frame', role: 'first_frame' } as const
const referenceVideo = { mode: 'r2v', operation: 'reference_media', role: 'reference_image' } as const
const editVideo = { mode: 'v2v', operation: 'edit_video', role: 'source_video' } as const

export const assetActions = {
  document: [],
  image: [
    { label: 'Edit original image', ...editImage },
    { label: 'Generate image from this reference', ...referenceImage },
    { label: 'Use as video first frame', ...firstFrame },
    { label: 'Create video from this reference', ...referenceVideo },
  ],
  video: [
    { label: 'Edit original video', ...editVideo },
    { label: 'Create video from motion reference', mode: 'r2v', operation: 'motion_transfer', role: 'motion_reference' },
    { label: 'Video Upscaling', mode: 'v2v', operation: 'upscale', role: 'source_video' },
  ],
  audio: [
    { label: 'Read with this audio', mode: 'vc', operation: 'voice_clone', role: 'reference_audio' },
    { label: 'Cover with this music', mode: 't2m', operation: 'music_cover', role: 'reference_audio' },
    { label: 'Create video with this voice tone', mode: 'r2v', operation: 'voice_reference', role: 'voice_reference' },
  ],
} as const

export const resultActions = {
  image: [
    { label: 'Image from References', ...referenceImage },
    { label: 'Image Editing', ...editImage },
    { label: 'Image to Video', ...firstFrame },
    { label: 'Video from References', ...referenceVideo },
    { label: 'Replace someone in a video', mode: 'v2v', operation: 'replace_subject', role: 'subject_reference' },
  ],
  video: [
    { label: 'Video Editing', ...editVideo },
    { label: 'Continue a video', mode: 'v2v', operation: 'extend_video', role: 'source_video' },
  ],
} as const
