#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod dashboard;
mod db;
mod edit;
mod i18n;
mod instance;
mod native_menu;
mod saved_consoles;
mod scheduler;
mod shortcuts;
mod sql;
mod table_shortcut;
mod ui;
mod update;
mod worker;
mod workspace;

fn main() -> eframe::Result {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--scheduler")
    {
        if let Err(error) = scheduler::run_background() {
            eprintln!("SQL scheduler: {error:#}");
            std::process::exit(1);
        }
        return Ok(());
    }
    let asked = match asked(std::env::args_os().skip(1).collect()) {
        Ok(asked) => asked,
        Err(error) => {
            rfd::MessageDialog::new()
                .set_title("DataCraft")
                .set_description(format!("{error:#}"))
                .set_level(rfd::MessageLevel::Error)
                .show();
            return Ok(());
        }
    };
    let demo = std::env::var("DATACRAFT_DEMO").is_ok_and(|v| !v.is_empty());
    let instance = if demo {
        None
    } else {
        match instance::start(&config::data_dir(), &asked) {
            instance::Start::First(instance) => instance,
            instance::Start::HandedOver => return Ok(()),
        }
    };
    let mut options = eframe::NativeOptions {
        viewport: ui::window_chrome::viewport(),
        ..Default::default()
    };
    // Demo mode (see app.rs): don't touch the user's persisted state.
    if demo {
        options.persistence_path = Some(std::env::temp_dir().join("datacraft-demo-state"));
        options.persist_window = false;
    }
    eframe::run_native(
        "DataCraft",
        options,
        Box::new(move |cc| {
            let app = app::DataCraftApp::new(cc, asked, instance);
            Ok(Box::new(app))
        }),
    )
}

/// What the command line asks for: nothing, a project's folder or a file, or a table shortcut.
fn asked(args: Vec<std::ffi::OsString>) -> anyhow::Result<instance::Request> {
    use instance::Request;
    let mut args = args.into_iter();
    let Some(first) = args.next() else {
        return Ok(Request::Show);
    };
    let asked = if first == "--open-table" {
        let payload = args.next().and_then(|p| p.into_string().ok());
        let payload =
            payload.ok_or_else(|| anyhow::anyhow!(i18n::tr("Missing table shortcut target")))?;
        table_shortcut::decode(&payload)?;
        Request::Table(payload)
    } else if first.to_string_lossy().starts_with('-') {
        // macOS and launchers add options of their own.
        return Ok(Request::Show);
    } else {
        // The one that runs may have started in another folder.
        Request::Path(std::path::absolute(first)?)
    };
    anyhow::ensure!(
        args.next().is_none(),
        i18n::tr("Unexpected shortcut arguments")
    );
    Ok(asked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_line_opens_a_folder() {
        use instance::Request;
        let of = |args: &[&str]| asked(args.iter().map(Into::into).collect());
        assert_eq!(of(&[]).unwrap(), Request::Show);
        assert_eq!(of(&["-psn_0_1"]).unwrap(), Request::Show);
        let here = std::env::current_dir().unwrap();
        assert_eq!(
            of(&["my shop"]).unwrap(),
            Request::Path(here.join("my shop"))
        );
        assert!(of(&["a", "b"]).is_err());
        assert!(of(&["--open-table"]).is_err());
    }
}
