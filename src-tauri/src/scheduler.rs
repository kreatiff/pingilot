//! Resource scheduler (M4): a 30-second tick that runs
//! `pingilot_core::scheduler::decide` for every service, plus the memory cap,
//! blank-page watchdog and resume-from-sleep handling. SPEC "Resource management".
