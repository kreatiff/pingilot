//! 1Password (M6): find and run `op`, match logins to the page's real URL,
//! fill through `ExecuteScript`. Secrets live only in `Zeroizing<String>` and
//! never cross the bridge, reach the UI webview, or appear in logs.
//! SPEC "Password manager: 1Password".
