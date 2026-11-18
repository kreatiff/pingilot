// TODO(M3): wrap navigator.mediaDevices.getUserMedia and getDisplayMedia, track
// live tracks, and post {type: "media", capturing: true|false} through
// window.__pingilot._post when the state changes. Rust combines it with
// IsDocumentPlayingAudioChanged to block suspend and unload during calls.
// SPEC: "Permissions, navigation and user agent" (Media tracking).
(() => {})();
