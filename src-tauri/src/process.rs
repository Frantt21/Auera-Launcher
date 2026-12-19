use std::process::Command;

/// Evita que un proceso hijo de consola abra una ventana de terminal en
/// Windows. En aplicaciones GUI no tiene efecto sobre su ventana.
pub fn hide_console(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = command;
    }
}
