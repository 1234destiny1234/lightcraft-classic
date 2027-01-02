## Fixes

- **TensorRT recovers when an FP16 engine won't build:** when TensorRT cannot build an FP16 engine for a model (for example "failed to create engine from network for fused node"), the app retries at FP32 instead of failing on every start, and the face-recognition status shows the precision actually used (#2786).
