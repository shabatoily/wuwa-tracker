use super::state::{AppState, Page};
use crate::{api, i18n::Locale, types::UpdateOffer};
use leptos::prelude::*;
use wasm_bindgen_futures::spawn_local;

#[component]
pub(super) fn PageTabs(state: AppState) -> impl IntoView {
    view! {
        <nav class="flex gap-2 mb-10">
            <button
                class=move || page_tab_class(state.page.get() == Page::Dashboard)
                on:click=move |_| state.page.set(Page::Dashboard)
            >
                {move || state.i18n.text("nav.dashboard")}
            </button>
            <button
                class=move || page_tab_class(state.page.get() == Page::Characters)
                on:click=move |_| {
                    state.page.set(Page::Characters);
                    state.selected_character_id.set(None);
                }
            >
                {move || state.i18n.text("nav.characters")}
            </button>
        </nav>
    }
}

#[component]
pub(super) fn Header(state: AppState) -> impl IntoView {
    view! {
        <header class="flex flex-col md:flex-row justify-between items-start md:items-center gap-6 mb-8 border-b border-slate-800 pb-6">
            <div>
                <div class="flex items-center gap-2 mb-1">
                    <span class="inline-flex h-3 w-3 rounded-full bg-blue-500"></span>
                    <span class="text-xs font-semibold tracking-wider text-blue-400 uppercase">"Wuthering Waves"</span>
                    <span class="text-xs text-slate-400">{concat!("v", env!("CARGO_PKG_VERSION"))}</span>
                </div>
                <h1 class="text-3xl md:text-4xl font-extrabold tracking-tight">
                    {move || state.i18n.text("header.title")}
                </h1>
            </div>
            <div class="flex flex-col sm:flex-row items-start sm:items-center gap-4">
                <Show when=api::is_tauri>
                    <UpdateControl state />
                </Show>
                <div class="flex items-center bg-slate-950/60 p-1 rounded-lg border border-slate-800/80">
                    <button
                        class=move || locale_button_class(state.i18n.locale() == Locale::Ko)
                        disabled=move || state.changing_language.get() || state.loading.get()
                        on:click=move |_| spawn_local(async move { state.change_language(Locale::Ko).await })
                    >"KO"</button>
                    <button
                        class=move || locale_button_class(state.i18n.locale() == Locale::En)
                        disabled=move || state.changing_language.get() || state.loading.get()
                        on:click=move |_| spawn_local(async move { state.change_language(Locale::En).await })
                    >"EN"</button>
                </div>
                <div class="text-[11px] text-slate-500 bg-slate-900/40 p-2.5 rounded-lg border border-slate-800">
                    <p class="mt-0.5">{move || state.i18n.text("header.timezone_warning")}</p>
                </div>
            </div>
        </header>
    }
}

#[component]
fn UpdateControl(state: AppState) -> impl IntoView {
    let available = RwSignal::new(None::<UpdateOffer>);
    let status = RwSignal::new(None::<&'static str>);
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    spawn_local(async move {
        if let Ok(Some(message)) = api::update_restart_error().await {
            error.set(Some(message));
        }
    });

    view! {
        <div class="max-w-xs text-xs">
            <button
                class=page_tab_class(false)
                disabled=move || busy.get()
                on:click=move |_| {
                    busy.set(true);
                    error.set(None);
                    let update = available.get_untracked();
                    spawn_local(async move {
                        if let Some(update) = update {
                            status.set(Some("update.installing"));
                            match api::install_update(&update.version).await {
                                Ok(()) if update.download_only => status.set(Some("update.download_opened")),
                                Ok(()) => return,
                                Err(message) => {
                                    available.set(None);
                                    status.set(None);
                                    error.set(Some(message));
                                }
                            }
                        } else {
                            status.set(Some("update.checking"));
                            match api::check_update().await {
                                Ok(Some(update)) => {
                                    available.set(Some(update));
                                    status.set(None);
                                }
                                Ok(None) => status.set(Some("update.latest")),
                                Err(message) => {
                                    status.set(None);
                                    error.set(Some(message));
                                }
                            }
                        }
                        busy.set(false);
                    });
                }
            >
                {move || match available.get() {
                    Some(update) => {
                        let key = if update.download_only { "update.download" } else { "update.install" };
                        state.i18n.format(key, &[("version", update.version)])
                    }
                    None => state.i18n.text("update.check"),
                }}
            </button>
            <p role="status" class="mt-1 text-slate-300">
                {move || status.get().map(|key| state.i18n.text(key))}
            </p>
            <p role="alert" class="mt-1 text-red-300 break-words">
                {move || error.get()}
            </p>
        </div>
    }
}

fn page_tab_class(active: bool) -> &'static str {
    if active {
        "px-4 py-2 text-sm font-bold rounded-lg border bg-blue-600/20 text-blue-400 border-blue-500"
    } else {
        "px-4 py-2 text-sm font-bold rounded-lg border bg-slate-900/60 text-slate-400 border-slate-800 hover:border-slate-700"
    }
}

fn locale_button_class(active: bool) -> &'static str {
    if active {
        "px-2.5 py-1 text-[11px] font-bold rounded bg-blue-600/35 text-blue-400 border border-blue-500/30"
    } else {
        "px-2.5 py-1 text-[11px] font-bold rounded text-slate-500 border border-transparent hover:text-slate-300"
    }
}
