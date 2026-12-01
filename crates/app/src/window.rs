//! Main window. Placeholder content until milestone M2.

use adw::prelude::*;
use gettextrs::gettext;

use crate::config;

pub fn build(app: &adw::Application) -> adw::ApplicationWindow {
    let status = adw::StatusPage::builder()
        .icon_name(format!("{}-symbolic", config::APP_ID))
        .title(config::APP_NAME)
        .description(gettext("See what's slowing you down. Fix it safely."))
        .vexpand(true)
        .build();

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&status));

    adw::ApplicationWindow::builder()
        .application(app)
        .title(config::APP_NAME)
        .default_width(960)
        .default_height(640)
        .width_request(360)
        .height_request(294)
        .content(&toolbar)
        .build()
}
