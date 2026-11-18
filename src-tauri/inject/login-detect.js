// TODO(M6): watch for a visible password or one-time-code field
// (MutationObserver, debounced 500 ms) and post
// {type: "loginForm", password: bool, otp: bool}. Never fills anything itself:
// secrets only ever arrive through a Rust ExecuteScript after a user action.
// SPEC: "Password manager: 1Password" (Triggers).
(() => {})();
