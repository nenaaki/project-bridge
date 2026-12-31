// リリースビルドではコンソール窓を出さない
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backlog;
mod cases;
mod claude;
mod cli;
mod gateway;
mod github;
mod icon;
mod issue_text;
mod knowledge;
mod local;
mod state;
mod store;
mod tray;
mod ui;

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    App, Bounds, Entity, QuitMode, TitlebarOptions, WindowBounds, WindowHandle, WindowOptions,
    prelude::*, px, size,
};
use gpui_platform::application;
use tray::TrayCommand;
use ui::MainView;

fn main() {
    application().run(|cx: &mut App| {
        // 画面の状態はウィンドウとは別に持ち続ける（ウィンドウを閉じてもトレイに常駐し、
        // 開き直したときに同じ状態を出すため）。起動時の確認もここで始まる
        let view = cx.new(MainView::new);
        let window: Rc<RefCell<Option<WindowHandle<MainView>>>> = Rc::default();

        // タスクトレイに常駐する。ウィンドウを閉じてもアプリは終えず、トレイの「終了」で終える
        match tray::install(&view.read(cx).tray_tooltip(cx)) {
            Ok((tray_icon, commands)) => {
                // GPUI は Windows では最後のウィンドウを閉じると終わるので、トレイの「終了」でだけ終えるようにする
                cx.set_quit_mode(QuitMode::Explicit);

                // 確認結果が変わったら、ツールチップを書き換える
                cx.observe(&view, move |view, cx| {
                    let _ = tray_icon.set_tooltip(Some(view.read(cx).tray_tooltip(cx)));
                })
                .detach();

                let view = view.clone();
                let window = window.clone();
                cx.spawn(async move |cx| {
                    while let Ok(command) = commands.recv().await {
                        cx.update(|cx| match command {
                            TrayCommand::ShowWindow => show_window(&view, &window, cx),
                            TrayCommand::Quit => cx.quit(),
                        });
                    }
                })
                .detach();
            }
            Err(e) => {
                // トレイが使えないときは、GPUI の既定どおり最後のウィンドウを閉じたら終える
                eprintln!("タスクトレイにアイコンを出せません: {e}");
            }
        }

        show_window(&view, &window, cx);
    });
}

/// ウィンドウを出す。開いていれば前に出し、閉じていれば開き直す
fn show_window(
    view: &Entity<MainView>,
    window: &Rc<RefCell<Option<WindowHandle<MainView>>>>,
    cx: &mut App,
) {
    let opened = *window.borrow();
    if let Some(handle) = opened
        && handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
    {
        cx.activate(true);
        return;
    }

    let bounds = Bounds::centered(None, size(px(960.), px(760.)), cx);
    let view = view.clone();
    let task = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("project-bridge".into()),
                ..Default::default()
            }),
            ..Default::default()
        },
        move |_, _| view,
    );
    let window = window.clone();
    cx.spawn(async move |_| match task.await {
        Ok(handle) => *window.borrow_mut() = Some(handle),
        Err(e) => eprintln!("ウィンドウを開けません: {e}"),
    })
    .detach();
    cx.activate(true);
}
