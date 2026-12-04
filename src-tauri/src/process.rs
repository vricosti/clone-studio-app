//! Child processes the shell itself starts (git, npm, the file manager...).
//! The engine's own children go through `cs_engine::children`.

/// No console window for a console program started by the app (Windows:
/// the app is a GUI program, so each such child would otherwise open one,
/// flashing). A no-op elsewhere.
pub fn no_window(cmd: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}
