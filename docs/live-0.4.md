# Local speech pipeline

The microphone feeds 16 kHz mono PCM to Vosk in 40 ms blocks. Intermediate text drives the listening indicator and can start local OCR while the user is still speaking. A partial transcript never authorizes an action.

When installed and enabled, Cohere Transcribe 2 Nano runs on the CPU after Vosk detects an utterance boundary. It uses a German language prompt and the tokenizer embedded in the pinned community ONNX export. We reuse the inference session and discard the audio buffer after the utterance. This is a two-pass pipeline. The final transcription can differ from the live words. Silence detection and segmentation remain dependent on Vosk.

Stop and cancel take priority from either recognizer. An approval must begin after the preview, and in two-pass mode both recognizers must agree on approval. The microphone pauses for synthesized speech. Sessions time out after ten minutes. Audio for one utterance is limited to 35 seconds.

## Regression checks

Run the latency executable with the replay command and one or more local raw signed 16-bit little-endian PCM files. Use the same audio across configurations. Compare the transcript, the resulting task, false activations on silence and time from the last spoken word to the first visible result. Replay timing excludes real-time microphone buffering and is not end-to-end voice latency.

The mic command starts the capture device briefly. It does not test recognition quality. The speaker command checks local speech synthesis without playback. Use an isolated desktop for the desktop-test feature. It can interact with real windows.

## Upstream packages

- [Vosk API](https://github.com/alphacep/vosk-api) and [German model](https://alphacephei.com/vosk/models/)
- [Cohere Transcribe 2 Nano ONNX INT8 export](https://huggingface.co/gn64/cohere-transcribe-2-nano-onnx-int8)
- [ONNX Runtime](https://onnxruntime.ai/)
