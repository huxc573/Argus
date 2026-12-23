//! WebDAV cloud backup dialog and restore dialog.
use super::super::*;
use super::Modal;
use crate::app_command::{AppCommand, RequestMeta};
use crate::frontend::widgets::{ButtonExt, ToastKind, Tone};
use argus_app::settings::transfer::{
    BackupCategory, ImportedConfig, merge_preferences_selected, merge_settings_selected,
};
use argus_app::webdav::WebDavConfig;
use gpui_kit::component::dialog::Dialog;

const FORM_KEYS: [&str; 6] = [
    "webdavUrl",
    "webdavUser",
    "webdavPassword",
    "webdavRemoteDir",
    "webdavDevice",
    "webdavKeep",
];

fn category_label(cat: BackupCategory) -> String {
    label(&format!("settings.webdav.cat.{}", cat.key()))
}

fn category_hint(cat: BackupCategory) -> String {
    label(&format!("settings.webdav.hint.{}", cat.key()))
}

impl Desktop {
    pub(in crate::frontend) fn open_webdav_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_dialog("webdav", json!({}), window, cx);
    }

    pub(super) fn init_webdav_forms(
        &mut self,
        args: &mut Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let config = self.webdav.clone();
        for key in FORM_KEYS {
            self.overlay.forms.remove(key);
        }
        self.form("webdavUrl", &config.url, window, cx);
        self.form("webdavUser", &config.username, window, cx);
        self.overlay.forms.insert(
            "webdavPassword".into(),
            cx.new(|cx| {
                let mut state = InputState::new(window, cx);
                state.set_masked(true, window, cx);
                state.set_value(config.password.clone(), window, cx);
                state
            }),
        );
        self.form("webdavRemoteDir", &config.remote_dir, window, cx);
        self.form("webdavDevice", &config.device_name, window, cx);
        self.form("webdavKeep", &config.keep_count.to_string(), window, cx);
        args["categories"] = json!(
            config
                .selected_categories()
                .iter()
                .map(|c| c.key())
                .collect::<Vec<_>>()
        );
        self.webdav_message = None;
    }

    pub(super) fn init_webdav_restore(
        &mut self,
        args: &mut Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        args["categories"] = json!(
            BackupCategory::default_backup_categories()
                .iter()
                .map(|c| c.key())
                .collect::<Vec<_>>()
        );
        self.webdav_remote.clear();
        self.webdav_selected = None;
        self.webdav_message = None;
        self.webdav_load_remote(window, cx);
    }

    fn form_text(&self, key: &str, cx: &App) -> String {
        self.overlay
            .forms
            .get(key)
            .map(|input| input.read(cx).value().to_string())
            .unwrap_or_default()
    }

    fn webdav_collect(&self, cx: &App) -> WebDavConfig {
        let mut config = self.webdav.clone();
        config.url = self.form_text("webdavUrl", cx).trim().to_owned();
        config.username = self.form_text("webdavUser", cx).trim().to_owned();
        config.password = self.form_text("webdavPassword", cx);
        config.remote_dir = self.form_text("webdavRemoteDir", cx).trim().to_owned();
        config.device_name = self.form_text("webdavDevice", cx).trim().to_owned();
        config.keep_count = self
            .form_text("webdavKeep", cx)
            .trim()
            .parse::<u32>()
            .unwrap_or(0);
        if let Some(modal) = self
            .overlay
            .modal
            .as_ref()
            .filter(|modal| modal.kind == dialogs::ModalKind::WebDav)
        {
            config.categories = modal_args_categories(&modal.args);
        }
        config
    }

    fn webdav_set_message(&mut self, ok: bool, message: impl Into<String>) {
        let message = message.into();
        if ok {
            self.notify_toast(ToastKind::Success, message.clone());
        } else {
            self.notify_toast(ToastKind::Error, message.clone());
        }
        self.webdav_message = Some(message);
    }

    fn webdav_save(&mut self, cx: &App) -> Result<WebDavConfig, String> {
        let mut config = self.webdav_collect(cx);
        config.validate(false)?;
        crate::webdav::save_config(&self.host, &mut config)?;
        self.webdav = config.clone();
        Ok(config)
    }

    fn webdav_save_clicked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.webdav_save(cx) {
            Ok(_) => {
                self.webdav_set_message(true, label("settings.webdav.saved"));
                window.refresh();
                cx.notify();
            }
            Err(error) => {
                self.webdav_set_message(false, error);
                window.refresh();
                cx.notify();
            }
        }
    }

    fn webdav_test_clicked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.webdav_busy {
            return;
        }
        let config = match self.webdav_save(cx) {
            Ok(config) => config,
            Err(error) => {
                self.webdav_set_message(false, error);
                window.refresh();
                cx.notify();
                return;
            }
        };
        self.webdav_busy = true;
        self.webdav_message = Some(label("settings.webdav.testing"));
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { crate::webdav::test_connection(&config) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.webdav_busy = false;
                match result {
                    Ok(()) => this.webdav_set_message(true, label("settings.webdav.connected")),
                    Err(error) => this.webdav_set_message(
                        false,
                        tr!("settings.webdav.testFailed", error = error),
                    ),
                }
                window.refresh();
                cx.notify();
            });
        })
        .detach();
        window.refresh();
        cx.notify();
    }

    fn webdav_backup_clicked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.webdav_busy {
            return;
        }
        let mut config = match self.webdav_save(cx) {
            Ok(config) => config,
            Err(error) => {
                self.webdav_set_message(false, error);
                window.refresh();
                cx.notify();
                return;
            }
        };
        if let Err(error) = config.validate(true) {
            self.webdav_set_message(false, error);
            window.refresh();
            cx.notify();
            return;
        }
        self.webdav_busy = true;
        self.webdav_message = Some(label("settings.webdav.backingUp"));
        let host = self.host.clone();
        let settings = self.held.settings.settings.clone();
        let prefs = self.prefs.values().clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    crate::webdav::backup_now(&host, &settings, &prefs, &mut config, false)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.webdav_busy = false;
                this.webdav = crate::webdav::load_config(&this.host);
                match result {
                    Ok((message, _)) => this.webdav_set_message(true, message),
                    Err(error) => this.webdav_set_message(false, error),
                }
                window.refresh();
                cx.notify();
            });
        })
        .detach();
        window.refresh();
        cx.notify();
    }

    fn webdav_open_restore_clicked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(error) = self.webdav_save(cx) {
            self.webdav_set_message(false, error);
            cx.notify();
            return;
        }
        self.open_dialog("webdavRestore", json!({}), window, cx);
    }

    fn webdav_load_remote(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.webdav_busy {
            return;
        }
        // The restore dialog has no WebDAV fields of its own: it uses the
        // configuration just saved by the dialog that opened it.
        let config = self.webdav.clone();
        if let Err(error) = config.validate(true) {
            self.webdav_message = Some(error);
            cx.notify();
            return;
        }
        self.webdav_busy = true;
        self.webdav_message = Some(label("settings.webdav.loadingList"));
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { crate::webdav::list_remote(&config) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.webdav_busy = false;
                match result {
                    Ok(list) => {
                        if this
                            .webdav_selected
                            .as_ref()
                            .is_none_or(|name| !list.iter().any(|b| &b.name == name))
                        {
                            this.webdav_selected = list.first().map(|b| b.name.clone());
                        }
                        this.webdav_remote = list;
                        this.webdav_message = None;
                    }
                    Err(error) => {
                        this.webdav_message = Some(tr!("settings.webdav.listFailed", error = error))
                    }
                }
                window.refresh();
                cx.notify();
            });
        })
        .detach();
        window.refresh();
        cx.notify();
    }

    fn webdav_restore_clicked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.webdav_busy {
            return;
        }
        let Some(name) = self.webdav_selected.clone() else {
            self.webdav_message = Some(label("settings.webdav.selectBackup"));
            cx.notify();
            return;
        };
        let config = self.webdav.clone();
        let categories = self
            .overlay
            .modal
            .as_ref()
            .filter(|m| m.kind == dialogs::ModalKind::WebDavRestore)
            .map(|m| modal_args_categories(&m.args))
            .unwrap_or_default();
        if categories.is_empty() {
            self.webdav_message = Some(label("settings.webdav.selectCategory"));
            cx.notify();
            return;
        }
        self.webdav_busy = true;
        self.webdav_message = Some(label("settings.webdav.downloading"));
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let bytes = crate::webdav::download_remote(&config, &name)?;
                    argus_app::settings::transfer::parse_package(&bytes)
                        .map_err(|_| argus_core::tr!("settings.webdav.corruptBackup"))
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.webdav_busy = false;
                match result {
                    Ok(imported) => {
                        this.webdav_confirm_restore(imported, categories, window, cx);
                    }
                    Err(error) => {
                        this.webdav_set_message(
                            false,
                            tr!("settings.webdav.restoreFailed", error = error),
                        );
                    }
                }
                window.refresh();
                cx.notify();
            });
        })
        .detach();
        window.refresh();
        cx.notify();
    }

    fn webdav_confirm_restore(
        &mut self,
        imported: ImportedConfig,
        categories: Vec<BackupCategory>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let names: Vec<String> = categories.iter().map(|c| category_label(*c)).collect();
        let summary = names.join(&label("settings.webdav.listSeparator"));
        let body = tr!("settings.webdav.restore.confirmBody", summary = summary);
        let imported_for_apply = imported.clone();
        let categories_for_apply = categories.clone();
        self.ask(
            label("settings.webdav.restore.confirmTitle"),
            body,
            label("settings.webdav.restore.confirmAction"),
            false,
            move |this, window, cx| {
                let selected = categories_for_apply.clone();
                if let Err(error) =
                    crate::webdav::restore_history(&this.host, &imported_for_apply, &selected)
                {
                    this.notify_toast(ToastKind::Error, error);
                    return;
                }
                crate::webdav::restore_webdav(&this.host, &imported_for_apply, &selected);
                let merged = merge_settings_selected(
                    &imported_for_apply.settings,
                    &this.held.settings.settings,
                    &selected,
                );
                let prefs = merge_preferences_selected(
                    &imported_for_apply.preferences,
                    this.prefs.values(),
                    &selected,
                );
                if !this.overlay.busy.insert("configTransfer".into()) {
                    return;
                }
                this.webdav = crate::webdav::load_config(&this.host);
                this.overlay.import_prefs_backup = Some(this.prefs.values().clone());
                this.overlay.pending_import_prefs = Some(prefs);
                this.request(
                    AppCommand::ApplyImportedSettings {
                        settings: Box::new(merged),
                    },
                    None,
                    RequestMeta::default(),
                    window,
                    cx,
                );
            },
            window,
            cx,
        );
    }

    pub(super) fn webdav_dialog(
        &mut self,
        dialog: Dialog,
        modal: &Modal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let p = self.nav.palette;
        let id = modal.id;
        let title = label("settings.webdav.dialogTitle");
        let status = self
            .webdav_message
            .clone()
            .or_else(|| {
                (!self.webdav.last_backup_at.is_empty()).then(|| {
                    format!(
                        "{} · {}",
                        self.webdav.last_backup_at, self.webdav.last_backup_message
                    )
                })
            })
            .unwrap_or_else(|| label("settings.webdav.neverBackedUp"));
        let selected = modal_args_categories(&modal.args);

        let mut body =
            div()
                .pt(px(20.))
                .px(px(24.))
                .pb(px(16.))
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(self.dialog_title(title))
                .child(
                    div()
                        .text_size(theme::font(12.5))
                        .text_color(p.muted)
                        .child(status),
                )
                .child(self.webdav_action_row(id, window, cx))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .p(px(12.))
                        .border_1()
                        .border_color(p.stroke)
                        .rounded(px(6.))
                        .bg(p.layer)
                        .child(
                            div()
                                .text_size(theme::font(13.))
                                .font_weight(theme::LABEL_WEIGHT)
                                .child(label("settings.webdav.settingsTitle")),
                        )
                        .child(div().flex().items_start().gap(px(12.)).child(
                            self.webdav_field_cell(
                                "settings.webdav.url",
                                "webdavUrl",
                                "https://dav.example.com/dav/",
                                window,
                                cx,
                            ),
                        ))
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .gap(px(12.))
                                .child(self.webdav_field_cell(
                                    "settings.webdav.username",
                                    "webdavUser",
                                    label("settings.webdav.usernamePlaceholder").as_str(),
                                    window,
                                    cx,
                                ))
                                .child(self.webdav_field_cell(
                                    "settings.webdav.password",
                                    "webdavPassword",
                                    label("settings.webdav.passwordPlaceholder").as_str(),
                                    window,
                                    cx,
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .gap(px(12.))
                                .child(self.webdav_field_cell(
                                    "settings.webdav.remoteDir",
                                    "webdavRemoteDir",
                                    "Argus",
                                    window,
                                    cx,
                                ))
                                .child(self.webdav_field_cell(
                                    "settings.webdav.device",
                                    "webdavDevice",
                                    label("settings.webdav.devicePlaceholder").as_str(),
                                    window,
                                    cx,
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .gap(px(12.))
                                .child(div().flex_1().min_w_0().child(self.webdav_field_cell(
                                    "settings.webdav.keep",
                                    "webdavKeep",
                                    "0",
                                    window,
                                    cx,
                                )))
                                .child(div().flex_1()),
                        ),
                )
                .child(
                    div()
                        .text_size(theme::font(13.))
                        .font_weight(theme::LABEL_WEIGHT)
                        .child(label("settings.webdav.contentTitle")),
                );

        for chunk in BackupCategory::ALL.chunks(2) {
            let mut row = div().flex().items_start().gap(px(12.));
            for &cat in chunk {
                row = row.child(self.webdav_category_cell(
                    cat,
                    selected.contains(&cat),
                    format!("webdav-cat-{}-{id}", cat.key()),
                    cx,
                ));
            }
            if chunk.len() == 1 {
                row = row.child(div().flex_1());
            }
            body = body.child(row);
        }

        dialog.child(self.dialog_body(id).child(body)).footer(
            self.measure(id, 1).child(
                self.dialog_footer()
                    .justify_between()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .pr(px(16.))
                            .text_size(theme::font(11.5))
                            .text_color(p.faint)
                            .child(label("settings.webdav.footerHint")),
                    )
                    .child(
                        self.btn(
                            format!("modal-{id}-close"),
                            label("common.close"),
                            None,
                            Tone::Plain,
                        )
                        .on_click(
                            cx.listener(|this, _, window, cx| this.close_overlay(window, cx)),
                        ),
                    ),
            ),
        )
    }

    fn webdav_field_cell(
        &self,
        label_key: &str,
        key: &str,
        placeholder: &str,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let p = self.nav.palette;
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(label(label_key)),
            )
            .child(div().when_some(self.overlay.forms.get(key), |d, input| {
                d.child(self.text_field(
                    input,
                    widgets::input(input),
                    placeholder.to_owned().into(),
                    true,
                    window,
                    cx,
                ))
            }))
            .into_any_element()
    }

    fn webdav_category_cell(
        &self,
        cat: BackupCategory,
        on: bool,
        key: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        div()
            .id(SharedString::from(key))
            .flex()
            .flex_1()
            .min_w_0()
            .items_start()
            .gap(px(8.))
            .p(px(6.))
            .rounded(px(6.))
            .cursor_pointer()
            .hover(move |s| s.bg(p.hover))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.webdav_toggle_category(cat);
                window.refresh();
                cx.notify();
            }))
            .child(checkbox_box(on, p).mt(px(1.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(
                        div()
                            .text_size(theme::font(13.))
                            .text_color(if on { p.ink } else { p.muted })
                            .child(category_label(cat)),
                    )
                    .child(
                        div()
                            .text_size(theme::font(11.))
                            .text_color(p.faint)
                            .child(category_hint(cat)),
                    ),
            )
            .into_any_element()
    }

    fn webdav_action_row(
        &self,
        id: u64,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                self.btn(
                    format!("webdav-row-backup-{id}"),
                    label("settings.webdav.backupNow"),
                    Some("DownloadIcon"),
                    Tone::Accent,
                )
                .inert(self.webdav_busy)
                .on_click(
                    cx.listener(|this, _, window, cx| this.webdav_backup_clicked(window, cx)),
                ),
            )
            .child(
                self.btn(
                    format!("webdav-row-restore-{id}"),
                    label("settings.webdav.restore.open"),
                    Some("UploadIcon"),
                    Tone::Plain,
                )
                .inert(self.webdav_busy)
                .on_click(
                    cx.listener(|this, _, window, cx| this.webdav_open_restore_clicked(window, cx)),
                ),
            )
            .child(
                self.btn(
                    format!("webdav-row-test-{id}"),
                    label("settings.webdav.test"),
                    None,
                    Tone::Plain,
                )
                .inert(self.webdav_busy)
                .on_click(cx.listener(|this, _, window, cx| this.webdav_test_clicked(window, cx))),
            )
            .child(
                self.btn(
                    format!("webdav-row-save-{id}"),
                    label("settings.webdav.save"),
                    None,
                    Tone::Plain,
                )
                .inert(self.webdav_busy)
                .on_click(cx.listener(|this, _, window, cx| this.webdav_save_clicked(window, cx))),
            )
            .when(self.webdav_busy, |d| {
                d.child(
                    div()
                        .ml(px(4.))
                        .text_size(theme::font(11.5))
                        .text_color(p.faint)
                        .child(label("settings.webdav.busy")),
                )
            })
            .into_any_element()
    }

    fn webdav_toggle_category(&mut self, cat: BackupCategory) {
        let Some(modal) = self.overlay.modal.as_mut().filter(|modal| {
            matches!(
                modal.kind,
                dialogs::ModalKind::WebDav | dialogs::ModalKind::WebDavRestore
            )
        }) else {
            return;
        };
        let mut cats = modal_args_categories(&modal.args);
        if let Some(pos) = cats.iter().position(|c| *c == cat) {
            cats.remove(pos);
        } else {
            cats.push(cat);
        }
        modal.args["categories"] = json!(cats.iter().map(|c| c.key()).collect::<Vec<_>>());
    }

    fn webdav_delete_clicked(
        &mut self,
        name: String,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.webdav_busy {
            return;
        }
        let body = tr!("settings.webdav.restore.deleteBody", name = title);
        let config = self.webdav.clone();
        let delete_name = name.clone();
        self.ask(
            label("settings.webdav.restore.deleteTitle"),
            body,
            label("settings.webdav.restore.deleteAction"),
            true,
            move |this, window, cx| {
                if this.webdav_busy {
                    return;
                }
                this.webdav_busy = true;
                this.webdav_message = Some(label("settings.webdav.restore.deleting"));
                let config = config.clone();
                let name = delete_name.clone();
                cx.spawn_in(window, async move |this, cx| {
                    let target = name.clone();
                    let result = cx
                        .background_executor()
                        .spawn(async move { crate::webdav::delete_remote(&config, &target) })
                        .await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.webdav_busy = false;
                        match result {
                            Ok(()) => {
                                if this.webdav_selected.as_deref() == Some(name.as_str()) {
                                    this.webdav_selected = None;
                                }
                                this.webdav_message = None;
                                this.notify_toast(
                                    ToastKind::Success,
                                    label("settings.webdav.restore.deleted"),
                                );
                                this.webdav_load_remote(window, cx);
                            }
                            Err(error) => {
                                this.webdav_message = Some(tr!(
                                    "settings.webdav.restore.deleteFailed",
                                    error = error
                                ));
                            }
                        }
                        window.refresh();
                        cx.notify();
                    });
                })
                .detach();
                window.refresh();
                cx.notify();
            },
            window,
            cx,
        );
    }

    pub(super) fn webdav_restore_dialog(
        &mut self,
        dialog: Dialog,
        modal: &Modal,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let p = self.nav.palette;
        let id = modal.id;
        let selected = modal_args_categories(&modal.args);
        let mut body = div()
            .pt(px(20.))
            .px(px(24.))
            .pb(px(18.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(self.dialog_title(label("settings.webdav.restore.title")))
            .when_some(self.webdav_message.clone(), |d, msg| {
                d.child(
                    div()
                        .text_size(theme::font(12.))
                        .text_color(p.muted)
                        .child(msg),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(theme::font(12.5))
                            .font_weight(theme::LABEL_WEIGHT)
                            .child(label("settings.webdav.restore.select")),
                    )
                    .child(
                        self.btn(
                            format!("webdav-restore-refresh-{id}"),
                            label("settings.webdav.restore.refresh"),
                            Some("RefreshIcon"),
                            Tone::Plain,
                        )
                        .inert(self.webdav_busy)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.webdav_load_remote(window, cx)),
                        ),
                    ),
            );

        if self.webdav_remote.is_empty() {
            body = body.child(div().text_size(theme::font(12.)).text_color(p.faint).child(
                if self.webdav_busy {
                    label("settings.webdav.restore.loading")
                } else {
                    label("settings.webdav.restore.empty")
                },
            ));
        } else {
            for backup in self.webdav_remote.clone() {
                let active = self.webdav_selected.as_deref() == Some(backup.name.as_str());
                let name = backup.name.clone();
                let title = backup.display_title();
                let row_id = format!("webdav-remote-{id}-{}", backup.name);
                let size = backup
                    .size
                    .map(|b| format!("{:.1} KB", b as f64 / 1024.))
                    .unwrap_or_default();
                let meta = [
                    backup.kind_label(),
                    backup.device_label(),
                    size,
                    backup.modified.clone().unwrap_or_default(),
                ]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
                let delete_name = name.clone();
                let delete_title = title.clone();
                body = body.child(
                    div()
                        .id(SharedString::from(row_id))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .p(px(8.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(if active { p.accent } else { p.stroke })
                        .bg(if active { p.hover } else { p.layer })
                        .child(
                            div()
                                .id(SharedString::from(format!(
                                    "webdav-remote-select-{id}-{}",
                                    backup.name
                                )))
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.webdav_selected = Some(name.clone());
                                    window.refresh();
                                    cx.notify();
                                }))
                                .child(
                                    div()
                                        .text_size(theme::font(13.))
                                        .text_color(p.ink)
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .text_size(theme::font(11.))
                                        .text_color(p.faint)
                                        .child(meta),
                                ),
                        )
                        .child(
                            self.btn(
                                format!("webdav-remote-delete-{id}-{}", backup.name),
                                "",
                                Some("TrashIcon"),
                                Tone::Ghost,
                            )
                            .accessibility_label(label("settings.webdav.restore.delete"))
                            .tooltip(|window, cx| {
                                widgets::tooltip(
                                    label("settings.webdav.restore.delete"),
                                    window,
                                    cx,
                                )
                            })
                            .inert(self.webdav_busy)
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.webdav_delete_clicked(
                                        delete_name.clone(),
                                        delete_title.clone(),
                                        window,
                                        cx,
                                    )
                                },
                            )),
                        ),
                );
            }
        }

        body = body.child(
            div()
                .mt(px(6.))
                .text_size(theme::font(12.5))
                .font_weight(theme::LABEL_WEIGHT)
                .child(label("settings.webdav.restore.content")),
        );
        for chunk in BackupCategory::ALL.chunks(2) {
            let mut row = div().flex().items_start().gap(px(12.)).mt(px(2.));
            for &cat in chunk {
                row = row.child(self.webdav_category_cell(
                    cat,
                    selected.contains(&cat),
                    format!("webdav-restore-cat-{}-{id}", cat.key()),
                    cx,
                ));
            }
            if chunk.len() == 1 {
                row = row.child(div().flex_1());
            }
            body = body.child(row);
        }

        dialog.child(self.dialog_body(id).child(body)).footer(
            self.measure(id, 1).child(
                self.dialog_footer()
                    .child(
                        self.btn(
                            format!("modal-{id}-back"),
                            label("common.cancel"),
                            None,
                            Tone::Plain,
                        )
                        .on_click(
                            cx.listener(|this, _, window, cx| this.close_overlay(window, cx)),
                        ),
                    )
                    .child(
                        self.btn(
                            format!("modal-{id}-restore-now"),
                            label("settings.webdav.restore.action"),
                            None,
                            Tone::Accent,
                        )
                        .inert(self.webdav_busy)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.webdav_restore_clicked(window, cx)
                        })),
                    ),
            ),
        )
    }
}

fn checkbox_box(checked: bool, p: theme::Palette) -> Div {
    div()
        .size(px(17.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .border_1()
        .border_color(if checked { p.accent } else { p.muted })
        .bg(if checked {
            p.accent
        } else {
            p.background.opacity(0.)
        })
        .when(checked, |d| {
            d.child(icon("CheckIcon", p.on_accent).size(px(12.)))
        })
}

fn modal_args_categories(args: &Value) -> Vec<BackupCategory> {
    args["categories"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().and_then(BackupCategory::parse))
        .collect()
}
