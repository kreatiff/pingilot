// TODO(M3): JS notification fallback. SPEC: "Notifications" (JS fallback).
// - Always: override ServiceWorkerRegistration.prototype.showNotification from
//   the page side to post {type: "notification", title, body, tag, silent}.
// - Only when Rust reports ICoreWebView2_24 is unavailable: replace
//   window.Notification with a class that posts the same message and reports
//   permission "granted".
(() => {})();
