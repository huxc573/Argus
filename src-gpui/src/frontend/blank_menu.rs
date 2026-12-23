//! The main window's blank-area context menu: quick tools and window controls
//! that belong to no row.
use super::caption::KEEP_ON_TOP;
use super::layout::INTERVALS;
use super::*;
use crate::app_command::UiCommand;

/// The keyboard shortcut each page opens with (Ctrl+1–9).
const PAGE_HINTS: [&str; 9] = [
    "Ctrl+1", "Ctrl+2", "Ctrl+3", "Ctrl+4", "Ctrl+5", "Ctrl+6", "Ctrl+7", "Ctrl+8", "Ctrl+9",
];

/// The state a blank-area menu is built from.
#[derive(Clone, Copy, Debug)]
struct BlankMenuState {
    page: Page,
    paused: bool,
    keep_on_top: bool,
    native_task_manager_opening: bool,
    exportable: bool,
}

/// The menu's entries, in order.
fn menu_items(state: BlankMenuState) -> Vec<MenuItem> {
    let mut items = vec![
        MenuItem::new(
            label("shell.more.runTask"),
            FrontendAction::Dialog("task".into(), json!({})),
        )
        .icon("RunTaskIcon")
        .hint("Ctrl+N"),
        MenuItem::new(
            label("shell.more.fileLock"),
            FrontendAction::Dialog("filelock".into(), json!({})),
        )
        .icon("LockIcon")
        .detail(label("shell.more.fileLockDetail")),
        MenuItem::separator(),
        MenuItem::new(
            label(if state.native_task_manager_opening {
                "settings.taskManager.openingNative"
            } else {
                "settings.taskManager.openNative"
            }),
            FrontendAction::Invoke(UiCommand::OpenNativeTaskManager),
        )
        .icon("ExternalLinkIcon")
        .disabled(state.native_task_manager_opening),
        MenuItem::separator(),
        MenuItem::new(
            label(if state.paused {
                "shell.resume"
            } else {
                "shell.pause"
            }),
            FrontendAction::Pause,
        )
        .icon(if state.paused {
            "PlayIcon"
        } else {
            "PauseIcon"
        }),
        MenuItem::new(label("shell.interval.label"), FrontendAction::CloseOverlay)
            .icon("TimerIcon")
            .submenu(
                INTERVALS
                    .iter()
                    .map(|ms| {
                        MenuItem::new(
                            tr!(
                                "shell.interval.option",
                                seconds = crate::regional::seconds(*ms)
                            ),
                            FrontendAction::Interval(*ms),
                        )
                    })
                    .collect(),
            ),
        MenuItem::new(
            label("shell.window.onTop"),
            FrontendAction::Preference(KEEP_ON_TOP.into(), json!(!state.keep_on_top)),
        )
        .icon("PinIcon")
        .checked(state.keep_on_top),
        MenuItem::separator(),
        MenuItem::new(
            label("settings.shortcuts.navigation"),
            FrontendAction::CloseOverlay,
        )
        .icon("AppsIcon")
        .submenu(
            PAGES
                .iter()
                .enumerate()
                .map(|(index, &(page, glyph))| {
                    MenuItem::new(
                        label(&format!("shell.page.{page}")),
                        FrontendAction::Page(page),
                    )
                    .icon(glyph)
                    .hint(PAGE_HINTS[index])
                    .checked(page == state.page)
                })
                .collect(),
        ),
    ];
    if state.page.is_list() {
        items.push(
            MenuItem::new(
                label("shell.more.exportCsv"),
                FrontendAction::ExportTableCsv,
            )
            .icon("DownloadIcon")
            .disabled(!state.exportable),
        );
    }
    let open = if state.page == Page::History {
        json!({ "open": { "history": true, "historyMouse": true } })
    } else {
        json!({})
    };
    items.push(
        MenuItem::new(
            label("settings.shortcuts.title"),
            FrontendAction::Dialog("shortcuts".into(), open),
        )
        .icon("KeyboardIcon"),
    );
    items
}

impl Desktop {
    /// Opens the blank-area menu at the right press's position. A child that
    /// already opened its own menu for the press keeps it.
    pub(in crate::frontend) fn blank_context_menu(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlay.popup.is_some() {
            return;
        }
        let state = BlankMenuState {
            page: self.nav.page,
            paused: self.paused,
            keep_on_top: self.keeps_on_top(),
            native_task_manager_opening: self.overlay.busy.contains("nativeTaskmgr"),
            exportable: self.exportable_table(cx).is_some(),
        };
        let items = menu_items(state);
        self.open_popup_at(items, at, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{BlankMenuState, INTERVALS, KEEP_ON_TOP, PAGE_HINTS, PAGES, menu_items};
    use crate::app_command::UiCommand;
    use crate::frontend::theme::label;
    use crate::frontend::{FrontendAction, Page};
    use serde_json::json;

    fn state(page: Page, paused: bool, keep_on_top: bool) -> BlankMenuState {
        BlankMenuState {
            page,
            paused,
            keep_on_top,
            native_task_manager_opening: false,
            exportable: true,
        }
    }

    #[test]
    fn list_pages_offer_export_and_other_pages_do_not() {
        let list = menu_items(state(Page::Services, false, false));
        assert!(
            list.iter()
                .any(|item| matches!(&item.action, FrontendAction::ExportTableCsv))
        );
        assert!(
            list.iter()
                .any(|item| item.label == label("settings.shortcuts.title"))
        );
        let other = menu_items(state(Page::About, false, false));
        assert!(
            !other
                .iter()
                .any(|item| matches!(&item.action, FrontendAction::ExportTableCsv))
        );
        let mut unexportable = state(Page::Services, false, false);
        unexportable.exportable = false;
        let disabled = menu_items(unexportable);
        assert!(disabled.iter().any(|item| {
            matches!(&item.action, FrontendAction::ExportTableCsv) && item.disabled
        }));
    }

    #[test]
    fn the_task_manager_entry_is_always_present_and_disabled_while_opening() {
        let items = menu_items(state(Page::Processes, false, false));
        let task_manager = items
            .iter()
            .find(|item| {
                matches!(
                    &item.action,
                    FrontendAction::Invoke(UiCommand::OpenNativeTaskManager)
                )
            })
            .expect("task manager item");
        assert!(!task_manager.disabled);
        assert_eq!(task_manager.label, label("settings.taskManager.openNative"));

        let mut opening = state(Page::Processes, false, false);
        opening.native_task_manager_opening = true;
        let items = menu_items(opening);
        let task_manager = items
            .iter()
            .find(|item| {
                matches!(
                    &item.action,
                    FrontendAction::Invoke(UiCommand::OpenNativeTaskManager)
                )
            })
            .expect("task manager item");
        assert!(task_manager.disabled);
        assert_eq!(
            task_manager.label,
            label("settings.taskManager.openingNative")
        );
    }

    #[test]
    fn pause_and_keep_on_top_show_and_toggle_their_state() {
        let paused = menu_items(state(Page::Processes, true, true));
        let pause = paused
            .iter()
            .find(|item| matches!(&item.action, FrontendAction::Pause))
            .expect("pause item");
        assert_eq!(pause.label, label("shell.resume"));
        assert_eq!(pause.icon, Some("PlayIcon"));

        let running = menu_items(state(Page::Processes, false, false));
        let pause = running
            .iter()
            .find(|item| matches!(&item.action, FrontendAction::Pause))
            .expect("pause item");
        assert_eq!(pause.label, label("shell.pause"));
        assert_eq!(pause.icon, Some("PauseIcon"));

        let on_top = running
            .iter()
            .find(|item| matches!(&item.action, FrontendAction::Preference(_, _)))
            .expect("on-top item");
        assert!(!on_top.checked);
        assert!(matches!(
            &on_top.action,
            FrontendAction::Preference(key, value) if key.as_str() == KEEP_ON_TOP && value == &json!(true)
        ));
        let pinned = menu_items(state(Page::Processes, false, true));
        let on_top = pinned
            .iter()
            .find(|item| matches!(&item.action, FrontendAction::Preference(_, _)))
            .expect("on-top item");
        assert!(on_top.checked);
        assert!(matches!(
            &on_top.action,
            FrontendAction::Preference(key, value) if key.as_str() == KEEP_ON_TOP && value == &json!(false)
        ));
    }

    #[test]
    fn submenus_list_every_interval_and_page_with_the_current_one_checked() {
        let items = menu_items(state(Page::Services, false, false));
        let interval = items
            .iter()
            .find(|item| item.label == label("shell.interval.label"))
            .expect("interval item");
        let intervals: Vec<u64> = interval
            .children
            .iter()
            .map(|item| match item.action {
                FrontendAction::Interval(ms) => ms,
                _ => panic!("an interval choice"),
            })
            .collect();
        assert_eq!(intervals, INTERVALS.to_vec());

        let pages = items
            .iter()
            .find(|item| item.label == label("settings.shortcuts.navigation"))
            .expect("pages item");
        assert_eq!(pages.children.len(), PAGES.len());
        for (index, item) in pages.children.iter().enumerate() {
            assert!(matches!(
                &item.action,
                FrontendAction::Page(page) if *page == PAGES[index].0
            ));
            assert_eq!(item.hint, Some(PAGE_HINTS[index]));
            assert_eq!(item.checked, PAGES[index].0 == Page::Services);
        }
    }
}
