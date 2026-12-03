# Opt-in JavaScript entropy snapshots

The host-neutral WASM wrapper has no entropy imports and never acquires entropy when an engine is created or when a deterministic roll is made. Applications that want a fresh initial seed can explicitly call `engine.createEntropySnapshot(options?)`. It requests exactly 32 raw bytes once from a trusted Web Crypto-compatible `getRandomValues` provider and returns `{ seed, snapshot }`. The snapshot uses the existing deterministic `createSnapshot` route; `options.stream` defaults to `0n` and is validated before the provider is inspected. Pass the returned seed and stream to `createSnapshot` to replay the same initial state and rolls.

When `options.crypto` is omitted (including `undefined`), the wrapper uses `globalThis.crypto`. Set `crypto: null` to disable acquisition; a missing global capability, explicit null, or a provider without callable `getRandomValues` raises `FourFaamWasmError` with code `entropy_unavailable`. A throwing crypto getter, throwing `getRandomValues` getter/call, or incompatible return raises `FourFaamWasmError` with code `entropy_acquisition_failed`. Errors expose no seed or next snapshot. The stream option, crypto option and provider method are each read once; a throwing crypto getter is an acquisition failure, while a throwing stream getter propagates before any acquisition. The provider method is invoked with the provider as its receiver. The wrapper copies provider bytes for the returned caller-owned `seed`, and the snapshot has a separate mutable seed array; it retains no provider or entropy state.

In browsers, use `globalThis.crypto` in a secure context where Web Crypto is available (typically HTTPS or localhost). The Node smoke fixture verifies Node.js v26.13.0 using the caller-supplied official `node:crypto` Web Crypto provider:

```js
import { webcrypto } from 'node:crypto';
const { seed, snapshot } = engine.createEntropySnapshot({ crypto: webcrypto });
```

The shared ESM wrapper has no Node-only imports. The provider is caller-supplied so applications can select an official Node fallback explicitly; this API does not claim support for unverified Node versions or other host providers. The call only delegates byte acquisition and makes no claim of statistical proof or security for the engine's game RNG. Record the returned seed, stream and applicable deterministic version metadata when keeping a replay.
