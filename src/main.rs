// リリースビルドではコンソール窓を出さない
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backlog;
mod cases;
mod claude;
mod cli;
mod gateway;
mod github;
mod hidden;
mod icon;
mod issue_text;
mod knowledge;
mod launch;
mod local;
mod log;
mod schedule;
mod state;
mod store;
mod tray;
mod ui;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{
    App, Bounds, Entity, QuitMode, TitlebarOptions, WindowBounds, WindowHandle, WindowOptions,
    prelude::*, px, size,
};
use gpui_platform::application;
use project_bridge::instance::{self, Instance};
use state::{EditorProposed, SettingsProposed};
use tray::TrayCommand;
use ui::MainView;

fn main() {
    let background = instance::started_in_background();
    // 2 つ動くと、案件の設定を互いに古い内容で上書きしてしまうので、2 つ目は始めない。
    // 利用者が起動したのなら、動いているほうのウィンドウを出す
    let instance = match Instance::claim(!background) {
        Ok(Some(instance)) => Some(instance),
        Ok(None) => return,
        Err(e) => {
            eprintln!("二重起動を確かめられません: {e}");
            None
        }
    };
    log::start(background);

    application().run(move |cx: &mut App| {
        // トレイの「終了」のほか、Windows からのサインアウトでも呼ばれる
        cx.on_app_quit(|_| {
            log::end();
            async {}
        })
        .detach();

        // 画面の状態はウィンドウとは別に持ち続ける（ウィンドウを閉じてもトレイに常駐し、
        // 開き直したときに同じ状態を出すため）。起動時の確認もここで始まる
        let view = cx.new(MainView::new);
        let window = Rc::new(MainWindow::new(view.clone()));

        // エディタの登録や設定の変更を頼まれたら、承認の欄を見せる
        let state = view.read(cx).state().clone();
        let asked = window.clone();
        cx.subscribe(&state.launch, move |_, _: &EditorProposed, cx| {
            asked.show(cx)
        })
        .detach();
        let asked = window.clone();
        cx.subscribe(&state.settings, move |_, _: &SettingsProposed, cx| {
            asked.show(cx)
        })
        .detach();

        if let Some(instance) = instance {
            show_when_started_again(instance, window.clone(), cx);
        }

        // タスクトレイに常駐する。ウィンドウを閉じてもアプリは終えず、トレイの「終了」で終える
        let tray = tray::install(&view.read(cx).tray_tooltip(cx));
        let in_tray = tray.is_ok();
        match tray {
            Ok((tray_icon, commands)) => {
                // GPUI は Windows では最後のウィンドウを閉じると終わるので、トレイの「終了」でだけ終えるようにする
                cx.set_quit_mode(QuitMode::Explicit);

                // 確認結果が変わったら、ツールチップを書き換える
                cx.observe(&view, move |view, cx| {
                    let _ = tray_icon.set_tooltip(Some(view.read(cx).tray_tooltip(cx)));
                })
                .detach();

                let window = window.clone();
                cx.spawn(async move |cx| {
                    while let Ok(command) = commands.recv().await {
                        cx.update(|cx| match command {
                            TrayCommand::ShowWindow => window.show(cx),
                            TrayCommand::Quit => {
                                log::write("トレイの「終了」が選ばれた");
                                cx.quit()
                            }
                        });
                    }
                })
                .detach();
            }
            Err(e) => {
                // トレイが使えないときは、GPUI の既定どおり最後のウィンドウを閉じたら終える
                log::error(&format!("タスクトレイにアイコンを出せません: {e}"));
            }
        }

        // Claude Code のために起動されたときは、作業のじゃまをしないようトレイにだけ入る
        if !background || !in_tray {
            window.show(cx);
        }
    });
}

/// もう 1 つ起動されたら、代わりにこちらのウィンドウを出す
fn show_when_started_again(instance: Instance, window: Rc<MainWindow>, cx: &mut App) {
    let (tx, rx) = async_channel::unbounded();
    std::thread::spawn(move || while instance.wait() && tx.send_blocking(()).is_ok() {});
    cx.spawn(async move |cx| {
        while rx.recv().await.is_ok() {
            cx.update(|cx| window.show(cx));
        }
    })
    .detach();
}

/// ただ 1 つのウィンドウ。閉じても中身（`view`）は残る
struct MainWindow {
    view: Entity<MainView>,
    handle: RefCell<Option<WindowHandle<MainView>>>,
    /// 開いている途中か（続けて頼まれても、2 つ開かないように）
    opening: Cell<bool>,
}

impl MainWindow {
    fn new(view: Entity<MainView>) -> Self {
        Self {
            view,
            handle: RefCell::default(),
            opening: Cell::new(false),
        }
    }

    /// ウィンドウを出す。開いていれば前に出し、閉じていれば開き直す
    fn show(self: &Rc<Self>, cx: &mut App) {
        if self.opening.get() {
            return;
        }
        let opened = *self.handle.borrow();
        if let Some(handle) = opened
            && handle
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
        {
            cx.activate(true);
            return;
        }

        self.opening.set(true);
        let bounds = Bounds::centered(None, size(px(960.), px(760.)), cx);
        let view = self.view.clone();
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
        let window = self.clone();
        cx.spawn(async move |_| {
            match task.await {
                Ok(handle) => *window.handle.borrow_mut() = Some(handle),
                Err(e) => log::error(&format!("ウィンドウを開けません: {e}")),
            }
            window.opening.set(false);
        })
        .detach();
        cx.activate(true);
    }
}
