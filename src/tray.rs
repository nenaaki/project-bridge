//! タスクトレイ（通知領域）のアイコン。
//!
//! アイコンの左クリックとメニューの操作を [`TrayCommand`] にして、非同期チャネルで GPUI 側に渡す。
//! アイコンのウィンドウメッセージは GPUI のメッセージループ（同じメインスレッド）で処理される。

use std::sync::Arc;

use async_channel::{Receiver, Sender};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON};

use crate::icon;

/// トレイからの指示
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    /// ウィンドウを出す
    ShowWindow,
    /// アプリを終える
    Quit,
}

const MENU_SHOW: &str = "show";
const MENU_QUIT: &str = "quit";

/// トレイアイコンを作る。戻り値の `TrayIcon` を捨てるとアイコンが消えるので持ち続けること
pub fn install(tooltip: &str) -> Result<(TrayIcon, Receiver<TrayCommand>), String> {
    let (tx, rx) = async_channel::unbounded();

    let menu = Menu::new();
    menu.append_items(&[
        &MenuItem::with_id(MENU_SHOW, "ウィンドウを表示", true, None),
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id(MENU_QUIT, "終了", true, None),
    ])
    .map_err(|e| e.to_string())?;

    let tray = TrayIconBuilder::new()
        .with_icon(make_icon()?)
        .with_tooltip(tooltip)
        .with_menu(Box::new(menu))
        // 左クリックはウィンドウを出す。メニューは右クリックで出す
        .with_menu_on_left_click(false)
        .build()
        .map_err(|e| e.to_string())?;

    TrayIconEvent::set_event_handler(Some(on_tray_event(tx.clone())));
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        let command = if event.id == MENU_SHOW {
            TrayCommand::ShowWindow
        } else if event.id == MENU_QUIT {
            TrayCommand::Quit
        } else {
            return;
        };
        let _ = tx.try_send(command);
    })));

    Ok((tray, rx))
}

fn on_tray_event(tx: Sender<TrayCommand>) -> impl Fn(TrayIconEvent) + Send + Sync + 'static {
    move |event| {
        let show = matches!(
            event,
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } | TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            }
        );
        if show {
            let _ = tx.try_send(TrayCommand::ShowWindow);
        }
    }
}

/// トレイに出る大きさちょうどで描く（縮められてにじまないように）
fn make_icon() -> Result<Icon, String> {
    // SAFETY: 画面の設定値を読むだけで、渡すポインタはない
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16) as u32;
    Icon::from_rgba(icon::rgba(size), size, size).map_err(|e| e.to_string())
}
