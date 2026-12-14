# Segal component inventory

[日本語版](#segal-の部品の棚卸し日本語版)

> The workspace builds the [Segal source and tests](../../../native/segal-cpui/) from [0ad916d](https://github.com/kein5/segal/tree/0ad916d69937f0c2c7a8d56dc9629dc8cf12629f) with its own CPUI dependency. Local React paths refer to the archived 0.8.x design.

This document keeps the state of each component of Segal for CPUI ([`segal-cpui`](../../../native/segal-cpui/)), compared with the usual components of shadcn/ui. It is stage 1 of the plan to grow Segal into a shadcn/ui for CPUI. Segal is grown for the components ASTAROT's screens need; covering every shadcn/ui component is not a goal.

- Segal source: [0ad916d](https://github.com/kein5/segal/tree/0ad916d69937f0c2c7a8d56dc9629dc8cf12629f), extracted from ASTAROT `4f154d70b` without changing the components.
- Checked against: CPUI 0.3.0 on 2026-12-15 for tooltip placement and the gaps below. Earlier checks covered `main` at `afbad585c` (2026-12-10), with `cpui` pinned to `=0.1.4`. The tooltip row and the gaps in CPUI were brought up to `cpui` `=0.2.0` on `main` at `2299144f4` (2026-12-10). The gaps in CPUI were checked again against `cpui` 0.2.0 on `main` at `ddf553fa4` (2026-12-10). The rows of the tokens, the theme projection, Button, Switch, Alert Dialog, Progress and Separator were brought up to stage 2 ([theme document](segal-theme.md)) on `main` at `f3522f1c8` (2026-12-11). The Field, Label row and the row of cpui#336 were brought up to the descriptions on the settings rows' controls, from `main` at `f51ff2ec1` (2026-12-11). The rows of the theme projection, Switch, Slider and Combobox were brought up to the switch's target that grows with UI scaling, from `main` at `e7cefbdac` (2026-12-11). The tooltip row and the row of cpui#336 were brought up to the row's info mark that assistive technology does not read, from `main` at `e7cefbdac` (2026-12-11). The tooltip row, the Field, Label row and the row of cpui#336 were brought up to the row whose name is followed by a sentence that stays on screen (`setting_row_with_lead`), from `main` at `b063db876` (2026-12-11). The same rows were brought up to the Experimental page's three features and the updater's check at start moving to that row, from `main` at `e542246fb` (2026-12-11)
- What was checked: the code of [`segal-cpui`](../../../native/segal-cpui/), and the calls in the CPUI screens (`native/ui`, `native/app`, `native/ui-vr`)
- Related documents: [ADR-021](../../adr/adr-021-native-ui-on-cpui.md) (the native UI on CPUI), [comparison of the Tauri app's components with shadcn/ui](shadcn-alignment.md) (Segal in `packages/segal/`, 2026-11-19), `DESIGN.md`

**Keeping this table current.** Update this table and "Checked against" in the ASTAROT PR that adopts a new Segal revision, starts using a Segal function on a screen, changes a state below or changes the version of `cpui`.

## How Segal is split

Segal keeps the split decided for the native UI. Interactive controls (text fields, switches, sliders, selects, buttons, lists, dialogs) are CPUI's own widgets. Segal gives them its look through the theme projection (`SegalTheme::to_cpui_theme`), or through a theme scoped to one widget in `widgets.rs`. Segal itself holds the tokens, the themes, the fonts, the window frame, and the layout parts that ASTAROT's screens share.

## States

| State | Meaning |
|---|---|
| Present | A screen can use it as it is, and it is drawn with Segal's tokens, by the projection or by a Segal function. |
| Partial | Something exists, but Segal's side is not finished: no screen uses it yet so its look is unchecked, a screen builds it by hand, or part of it does not follow the tokens. The note says what is missing. |
| Missing | Neither CPUI nor Segal has it, and ASTAROT is expected to need it. |
| Not needed | No current screen needs it. The "CPUI" column says whether CPUI has it, for when a screen does. |

In the tables, "projection" means the widget is drawn only through `to_cpui_theme`, with no Segal function of its own. "Tauri" says whether the Tauri app's Segal (`packages/segal/`) has the component; that is where the look comes from.

## Foundation

| Part | State | Segal | Used by | Notes |
|---|---|---|---|---|
| Tokens (colors, spacing, radii, type) | Present | `tokens.rs` | Every screen | The colors are two scales of ten steps and the roles that take them ([theme document](segal-theme.md)) |
| Theme derivation (presets, the user's theme) | Present | `themes.rs` | Appearance page | Tested against the TypeScript derivation (`tests/data/theme_tokens.txt`) |
| Theme projection | Partial | `SegalTheme::to_cpui_theme` | Every screen | Every color of CPUI's theme is a role, and the tests of the ten rules of color check it in every preset and in the sweep of the user's own colors ([theme document](segal-theme.md)). What CPUI fixes is left: the white knob of a switch that is off, a field's edge that does not change under the pointer, and the sizes inside a widget. UI scaling reaches the control heights, but the switch's track stays 36 × 20 px and a slider 16 px tall at any scaling |
| Fonts | Present | `fonts.rs` | Every window | Japanese-first stacks, with the font source swappable. See "Gaps in CPUI" below |
| Motion | Partial | `SegalMotion` (`fast` 0.12 s, `normal` 0.22 s, reduced motion) | Every screen | The spring defaults of the plan (critically damped, parameters from the settle time) are not tokens yet |
| Window frame and title bar | Present | `title_bar.rs` | Settings window (`native/ui/src/settings.rs`, `native/app/src/window_chrome.rs`) | Drawn without the system's decorations |

## Components

| Component | State | CPUI | Segal | Used by | Tauri | Notes |
|---|---|---|---|---|---|---|
| Button | Present | `button` | Projection, `danger_button`, `danger_theme`, `idle_danger_theme` | Most pages | Yes | The danger look (red words on no fill) is `danger_button` or `danger_theme`: stop speech on the panel, stop all in the VR routes panel, removing a model of the user's own. While a press would do nothing, the stops are drawn at half strength with `idle_danger_theme` (`DangerButton::idle`) and stay enabled, keeping the Tab order and the tooltip. CPUI's filled danger button is not used |
| Input | Present | `text_input` | Projection | Panel, settings search, message format, user models | Yes | |
| Textarea | Partial | `textarea` | Projection | None | Yes | No screen uses a multi-line field yet |
| Checkbox | Present | `checkbox` | Projection | Model downloads, runtime setup, settings frame, translation | — | |
| Radio Group | Present | `radio` | Projection | Settings frame | — | The screen lays out the choices itself |
| Switch | Partial | `switch` | Projection, `scaled_switch` | Panel, settings pages | Yes | Its track is fixed at 36 × 20 px in CPUI, so UI scaling does not change it. `scaled_switch` stands it in a box as large as the track would be at the scaling, and a press anywhere in the box toggles it (impeccable critique P2 #13); every switch of the panel and the settings pages is one, which a test of `native/ui` checks. While it is off its knob is white in CPUI, where the Tauri app's is a light grey; on, both are the text color of the primary fill |
| Slider | Present | `slider` | Projection | Settings rows, UI size | — | Its height and its thumb are fixed at 16 px in CPUI, so UI scaling does not make its target taller. Segal does not change it: a press beside the slider cannot give it a value |
| Select | Present | `select` | Projection | Panel, device, TTS, user models, settings rows | Yes | |
| Combobox | Partial | `combobox` | `combobox` | None | Yes | The Segal function and its tests exist, but no screen calls it. Its field is as tall as the scaled controls and takes a press anywhere on it, at any scaling, which a test checks; the plan says scaling does not reach its target |
| Toggle | Present | `toggle` | Projection | Panel | Yes | |
| Toggle Group | Partial | `toggle_group` | Projection | None | Yes | Look unchecked |
| Tabs | Partial | `tabs` | `tabs`, `tab_panel` | None | — | The Segal functions and their tests exist, but no screen calls them |
| Sidebar | Present | `sidebar_item` | `sidebar_entry`, `sidebar_action`, `sidebar_group`, `sidebar_group_rule`, `sidebar_width`, `sidebar_compact_width` | Settings frame | — | `sidebar` and `sidebar_item` are not called by any screen |
| Dialog | Present | `dialog` | `dialog`, `focus_when_shown` | Model downloads, runtime setup, settings, servers, telemetry, translation, virtual mic | Yes | |
| Alert Dialog | Partial | `alert_dialog` | `confirm_dialog` | None | — | No screen calls it. A destructive question's confirming button is red words on the dialog's ground, without the edge CPUI does not draw |
| Accordion, Collapsible | Present | `accordion`, `collapsible` | `fold` | About, message format, model downloads, settings frame, telemetry | — | |
| Dropdown Menu | Present | `dropdown_menu`, `menu_item` | Projection | Panel, advanced page | — | |
| Tooltip | Present | `Element::tooltip` | `setting_row_with_focus`, `setting_row_with_lead` | Panel, settings rows, settings frame | Yes | CPUI opens its tooltip on keyboard focus too, also on a label's info mark. Segal adds one only for a settings row's control: the row's tooltip belongs to its label and opens while the control has the keyboard, which CPUI's tooltip does not do. A settings row's mark is left out for assistive technology, as the Tauri app's is: the row's controls tell the description (`aria_description`). In a row whose name is followed by a sentence that stays on screen (`setting_row_with_lead`: the usage data row, the Experimental page's three features and the updater's check at start), the mark follows the sentence. Hovering over the sentence opens the tooltip below it when there is room. When Tab focuses the switch, the tooltip opens below the sentence in a two-column row. In a narrow window with the switch below the sentence, it opens above the sentence to keep the switch visible. Usage data precedes the settings folder to leave room for the wrapped tooltip (`DESIGN.md`: what leaves the PC, and what a switch changes beyond itself) |
| Progress | Present | `progress` | `progress` | Model downloads, panel, runtime setup, updater, virtual mic | Yes | Segal adds the bar for work of unknown length. The value takes the active state's color, which reaches 3:1 on the groove in every theme |
| Toast | Partial | `toast` | `toast`, `place_toasts` | Panel, settings | — | No screen calls `place_toasts`, so toasts show where CPUI puts them by default |
| List | Present | `list` | Projection | Settings (developer tools' list of settings) | — | |
| Scroll Area | Present | `scroll` | Projection | Panel, settings frame, settings | — | |
| Separator | Present | `separator` | `separator` | Model downloads, runtime setup, user models | — | `separator` draws the hairline between regions; CPUI's own takes a field's edge |
| Field, Label | Present | `field` (unused) | `setting_row`, `setting_row_with_focus`, `setting_row_with_lead`, `lead_description`, `RowDescription`, `section_header` | Settings pages | Yes | Screens call `setting_row_with_focus`, and `setting_row_with_lead` for the usage data row, the Experimental page's three features and the updater's check at start; plain `setting_row` is not called. The controls of a row carry its description (`RowDescription::row_description`, and `SwitchOptions::description` for a `scaled_switch`) |
| Card | Partial | `card` | `setting_group` | Settings pages | Yes | `setting_group` is the settings' card. There is no general card |
| Badge | Partial | `badge` | Inside `restart_offer` only | Appearance and settings (restart offer) | Yes | No badge on its own |
| Alert | Partial | `alert` | `status_readout` | Most pages | — | `status_readout` (a bar on the left in the tone's color) does the job of an inline alert. CPUI's alert is unused |
| Popover | Partial | `popover`, `overlay` | — | Settings frame (search results, the widened rail) | Yes | The settings frame builds both with `overlay` |
| Command | Partial | — | — | Settings frame (settings search) | — | The search is built in the screen, not as a shared component |
| Skeleton | Partial | `skeleton` | Projection | None | — | Look unchecked |
| Spinner | Partial | `spinner` | Projection | None | — | Look unchecked |
| ChoiceCard | Missing | — | — | — | Yes | |
| InlineConfirm | Missing | — | — | — | Yes | |
| Kbd | Not needed | `kbd` | — | — | — | |
| Sheet, Drawer | Not needed | `sheet`, `drawer` | — | — | — | |
| Context Menu, Menubar | Not needed | `context_menu`, `menu_bar` | — | — | — | |
| Table, Data Table | Not needed | `table` | — | — | — | |
| Calendar, Date Picker | Not needed | `calendar`, `date_picker` | — | — | — | |
| Hover Card | Not needed | `hover_card` | — | — | — | |
| Avatar | Not needed | `avatar` | — | — | — | |
| Empty | Not needed | `empty` | — | — | — | |
| Resizable | Not needed | `resizable` | — | — | — | |
| Breadcrumb | Not needed | — | — | — | — | |
| Pagination | Not needed | — | — | — | — | |
| Chart | Not needed | — (`canvas`) | — | — | — | |
| Carousel | Not needed | — | — | — | — | |

CPUI also has a number input, a color picker, a segmented control, a tree and a reorderable list. No screen uses them, and they are left out of the table until one does.

## Components of ASTAROT's own

| Component | State | Segal | Used by | Notes |
|---|---|---|---|---|
| Status readout | Present | `status_readout` | Most pages, VR routes panel | |
| Restart offer | Present | `restart_offer` | Appearance, settings | |
| Named group for assistive technology | Present | `group` | Panel | |
| Level meter | Partial | — | Device page, virtual mic, panel | Each screen draws its own meter with `canvas` |
| Predicted load bar, resource readout | Missing | — | — | Not on the CPUI screens yet |
| Overlays | Partial | `SegalTheme`, `status_readout` | VR routes panel (`native/ui-vr`) | The caption overlay (`native/overlay`) uses neither CPUI nor Segal |

## Gaps in CPUI that Segal works around

| Upstream | State on 2026-12-10 | What ASTAROT does since 0.2.0 |
|---|---|---|
| [cpui#334](https://github.com/DEEIX-AI/cpui/issues/334) Same-frame relayout told apart from the first frame after a restore | Closed | The visibility hotkey asks CPUI whether the window is minimized (`AppControl::is_window_minimized`) instead of guessing it from the timing of frames (`native/ui/src/hotkey_state.rs`). `focus_when_shown` is not tied to this issue |
| [cpui#336](https://github.com/DEEIX-AI/cpui/issues/336) Accessible description on controls | Closed | A label's info mark that takes the keyboard, as a heading's does, is named by the label and tells the description as its accessible description (`aria_description`). Each control of a settings row whose keyboard focus opens the row's tooltip carries the description the same way (`RowDescription::row_description`, and `SwitchOptions::description` for a `scaled_switch`). The row's own mark is left out of what assistive technology reads, as the Tauri app's is. The switch of a row with a sentence under its name is described by that sentence, then the details (`lead_description`) |
| [cpui#326](https://github.com/DEEIX-AI/cpui/issues/326) Japanese text in Simplified Chinese glyph forms on Windows ([cpui#341](https://github.com/DEEIX-AI/cpui/pull/341)) | Closed, merged | `fonts.rs` stays: it puts the app's own font first (the packaged Noto Sans JP, or the user's choice) and sets `cjk_language` to `ja` whatever the interface language. CPUI's own fallback no longer needs it |

All three closed on 2026-12-08, and CPUI 0.2.0 was published after that. The fixes for [cpui#437 through #445](https://github.com/DEEIX-AI/cpui/compare/v0.3.0...02e76a4) landed after 0.3.0. Keep the workarounds for Tab, focus, pointer targets and tooltips until a release includes them.

---

# Segal の部品の棚卸し（日本語版）

> [Segalの部品と試験](../../../native/segal-cpui/)は[0ad916d](https://github.com/kein5/segal/tree/0ad916d69937f0c2c7a8d56dc9629dc8cf12629f)から取り込みました。CPUIの版はワークスペースで指定します。Reactのパスは0.8.xの設計記録です。

この文書は、CPUI 版 Segal（[`segal-cpui`](../../../native/segal-cpui/)）の部品の状態を、shadcn/ui の定番の部品と並べて記録する。Segal を CPUI 版の shadcn/ui として育てる計画の、段1にあたる。Segal は ASTAROT の画面が必要とする部品に限って育てる。shadcn/ui の部品を網羅することは目指さない。

- 確かめた版: 2026-12-15にCPUI 0.3.0でツールチップの位置と下記の不足を確認した。以前の確認は`main` の `afbad585c`（2026-12-10）。`cpui` は `=0.1.4` に固定。ツールチップの行と CPUI 側の不足の節は、`main` の `2299144f4`（2026-12-10）で `cpui` を `=0.2.0` に上げたときに直した。CPUI 側の不足の節は、`main` の `ddf553fa4`（2026-12-10）で `cpui` 0.2.0 と照らして見直した。トークン、テーマ投影、Button、Switch、Alert Dialog、Progress、Separator の行は、`main` の `f3522f1c8`（2026-12-11）で段2（[テーマの文書](segal-theme.md#cpui-版-segal-のテーマ日本語版)）に合わせて直した。Field、Label の行と cpui#336 の行は、`main` の `f51ff2ec1`（2026-12-11）から、設定の行のコントロールに説明を付けたことに合わせて直した。テーマ投影、Switch、Slider、Combobox の行は、`main` の `e7cefbdac`（2026-12-11）から、UI の拡大率に合わせて広がるスイッチの押せる範囲に合わせて直した。ツールチップの行と cpui#336 の行は、`main` の `e7cefbdac`（2026-12-11）から、行の i の印を支援技術に出さないことに合わせて直した。ツールチップの行、Field、Label の行と cpui#336 の行は、`main` の `b063db876`（2026-12-11）から、名前の下に画面に残る1文を置く行（`setting_row_with_lead`）に合わせて直した。同じ行を、`main` の `e542246fb`（2026-12-11）から、試せる機能のページの3つの機能と更新の「起動時に確認する」をその行に移したことに合わせて直した
- Segal のソース: [0ad916d](https://github.com/kein5/segal/tree/0ad916d69937f0c2c7a8d56dc9629dc8cf12629f)。ASTAROT の `4f154d70b` から部品を変えずに移した。
- 確かめたもの: [`segal-cpui`](../../../native/segal-cpui/) のコードと、CPUI の画面（`native/ui`、`native/app`、`native/ui-vr`）からの呼び出し
- 関連する文書: [ADR-021](../../adr/adr-021-native-ui-on-cpui.md)（CPUI によるネイティブ UI）、[Tauri のアプリの部品と shadcn/ui の照合](shadcn-alignment.md#部品の棚卸し-shadcnui-との照合日本語版)（`packages/segal/` の Segal、2026-11-19）、`DESIGN.md`

**表の更新。** Segal の参照先や `cpui` の版を変えるときは、ASTAROT 側の PR でこの表と「確かめた版」を更新する。画面で Segal の関数を使い始めたときや、下の状態が変わったときも同じ。

## Segal の分け方

Segal は、ネイティブ UI で決めた二分割を保つ。対話する部品（文字の入力欄、スイッチ、スライダー、選択欄、ボタン、一覧、ダイアログ）は CPUI 本体の部品を使う。Segal はテーマ投影（`SegalTheme::to_cpui_theme`）か、`widgets.rs` で部品ごとに絞ったテーマで、それらに見た目を与える。Segal 自身は、トークン、テーマ、フォント、窓の枠と、ASTAROT の画面が共有するレイアウトの部品を持つ。

## 状態の区分

| 状態 | 意味 |
|---|---|
| ある | 画面でそのまま使え、テーマ投影か Segal の関数によって Segal のトークンで描かれる。 |
| 部分的 | 何かはあるが、Segal 側の仕上げが足りない。どの画面も使っていないので見た目を確かめていない、画面の側で手作りしている、一部がトークンに従わない、のいずれか。足りない点を備考に書く。 |
| 無い | CPUI 本体にも Segal にも無く、ASTAROT で要る見込みがある。 |
| 不要 | 今の画面には要らない。画面で要るようになったときのために、CPUI 本体にあるかどうかを「CPUI」の列に示す。 |

表の「投影」は、Segal に専用の関数が無く、`to_cpui_theme` だけで描かれることを指す。「Tauri」の列は、Tauri のアプリの Segal（`packages/segal/`）にその部品があるかどうかを示す。見た目の出どころはそちらにある。

## 土台

| 部分 | 状態 | Segal | 使っている画面 | 備考 |
|---|---|---|---|---|
| トークン（色、間隔、角丸、文字） | ある | `tokens.rs` | すべての画面 | 色は、10段の階調2つと、その段を取る役割からなる（[テーマの文書](segal-theme.md#cpui-版-segal-のテーマ日本語版)） |
| テーマの導出（プリセット、利用者のテーマ） | ある | `themes.rs` | 外観のページ | TypeScript 版の導出結果（`tests/data/theme_tokens.txt`）との突き合わせ試験がある |
| テーマ投影 | 部分的 | `SegalTheme::to_cpui_theme` | すべての画面 | CPUI のテーマの色はどれも役割で、10の色の決まりの試験が、すべてのプリセットと利用者の色の掃引で確かめる（[テーマの文書](segal-theme.md#cpui-版-segal-のテーマ日本語版)）。CPUI が固定している部分は残る。オフのスイッチの白いつまみ、ポインターの下で変わらない入力欄の縁、部品の中の寸法がそれにあたる。UI の拡大縮小はコントロールの高さには届くが、スイッチのトラックはどの倍率でも 36 × 20 px、スライダーの高さは 16 px のまま |
| フォント | ある | `fonts.rs` | すべてのウィンドウ | 日本語を優先するフォントの並びを持ち、フォントの供給元を差し替えられる。下の「CPUI 側の不足」も参照 |
| 動き | 部分的 | `SegalMotion`（`fast` 0.12 秒、`normal` 0.22 秒、動きを減らす設定） | すべての画面 | 計画にあるばねの既定値（臨界減衰、収束までの時間から求めるパラメータ）は、まだトークンになっていない |
| 窓の枠とタイトルバー | ある | `title_bar.rs` | 設定のウィンドウ（`native/ui/src/settings.rs`、`native/app/src/window_chrome.rs`） | OS の装飾を使わずに描く |

## 部品

| 部品 | 状態 | CPUI | Segal | 使っている画面 | Tauri | 備考 |
|---|---|---|---|---|---|---|
| Button | ある | `button` | 投影、`danger_button`、`danger_theme`、`idle_danger_theme` | ほとんどのページ | あり | danger の見た目（塗りのない赤い文字）は `danger_button` か `danger_theme` で描く。パネルの読み上げの停止、VR のルートのパネルのすべて停止、ユーザーモデルの削除が使う。押しても何も起きない間、停止のボタンは `idle_danger_theme`（`DangerButton::idle`）で半分の強さに描き、使える状態のまま Tab の順番とツールチップを保つ。CPUI の塗りつぶしの danger ボタンは使わない |
| Input | ある | `text_input` | 投影 | パネル、設定の検索、メッセージの書式、ユーザーモデル | あり | |
| Textarea | 部分的 | `textarea` | 投影 | なし | あり | 複数行の入力欄を使う画面はまだ無い |
| Checkbox | ある | `checkbox` | 投影 | モデルの取得、ランタイムの準備、設定の枠、翻訳 | — | |
| Radio Group | ある | `radio` | 投影 | 設定の枠 | — | 選択肢の並べ方は画面の側で組む |
| Switch | 部分的 | `switch` | 投影、`scaled_switch` | パネル、設定の各ページ | あり | トラックが CPUI の中で 36 × 20 px に固定されていて、UI の拡大縮小で大きさが変わらない。`scaled_switch` は、その倍率でトラックが取るはずの大きさの箱にスイッチを置き、箱のどこを押しても切り替える（impeccable の批評の P2 #13）。パネルと設定の各ページのスイッチはすべてこれで、`native/ui` の試験が確かめる。オフのつまみは CPUI の中で白に固定されていて、Tauri 版の薄い灰色と違う。オンのつまみは、どちらも主な塗りの上の文字の色 |
| Slider | ある | `slider` | 投影 | 設定の行、UI の大きさ | — | 高さとつまみが CPUI の中で 16 px に固定されていて、UI の拡大縮小で押せる範囲の高さが変わらない。スライダーの横を押しても値を決められないので、Segal は変えていない |
| Select | ある | `select` | 投影 | パネル、デバイス、TTS、ユーザーモデル、設定の行 | あり | |
| Combobox | 部分的 | `combobox` | `combobox` | なし | あり | Segal の関数と試験はあるが、どの画面も呼んでいない。入力欄は拡大縮小したコントロールの高さで、どの倍率でも欄のどこを押しても開く。試験が確かめる。計画書は、押せる範囲に拡大縮小が効かないとしている |
| Toggle | ある | `toggle` | 投影 | パネル | あり | |
| Toggle Group | 部分的 | `toggle_group` | 投影 | なし | あり | 見た目は未確認 |
| Tabs | 部分的 | `tabs` | `tabs`、`tab_panel` | なし | — | Segal の関数と試験はあるが、どの画面も呼んでいない |
| Sidebar | ある | `sidebar_item` | `sidebar_entry`、`sidebar_action`、`sidebar_group`、`sidebar_group_rule`、`sidebar_width`、`sidebar_compact_width` | 設定の枠 | — | `sidebar` と `sidebar_item` はどの画面も呼んでいない |
| Dialog | ある | `dialog` | `dialog`、`focus_when_shown` | モデルの取得、ランタイムの準備、設定、サーバー、テレメトリー、翻訳、仮想マイク | あり | |
| Alert Dialog | 部分的 | `alert_dialog` | `confirm_dialog` | なし | — | どの画面も呼んでいない。取り消せない操作を問うときの確定のボタンは、ダイアログの地の上の赤い文字で、CPUI が描かない縁は無い |
| Accordion、Collapsible | ある | `accordion`、`collapsible` | `fold` | このアプリについて、メッセージの書式、モデルの取得、設定の枠、テレメトリー | — | |
| Dropdown Menu | ある | `dropdown_menu`、`menu_item` | 投影 | パネル、詳細設定のページ | — | |
| Tooltip | ある | `Element::tooltip` | `setting_row_with_focus`、`setting_row_with_lead` | パネル、設定の行、設定の枠 | あり | CPUI のツールチップはキーボードのフォーカスでも開き、ラベルの i の印でも CPUI のものを使う。Segal が足すのは設定の行のコントロールの分だけ。行のツールチップはラベルに付き、コントロールにキーボードがある間に開く。CPUI のツールチップはそうは開かない。設定の行の i の印は、Tauri 版と同じく支援技術に出さない。説明は行のコントロールが伝える（`aria_description`）。名前の下に画面に残る1文を置く行（`setting_row_with_lead`。利用状況の送信の行、試せる機能のページの3つの機能、更新の「起動時に確認する」）では、印はその文の後ろに付く。文にポインターを置くと、下に空きがあれば文の下にツールチップが開く。Tabでスイッチにフォーカスを移すと、文とスイッチが横に並ぶ行では文の下に開く。窓が狭くてスイッチが文の下にあるときは、スイッチを隠さないように文の上に開く。折り返した説明が収まるように利用状況の送信を設定ファイルの前に置く（`DESIGN.md` の、PC の外に出るものと、スイッチがそれ自身の外で変えるもの） |
| Progress | ある | `progress` | `progress` | モデルの取得、パネル、ランタイムの準備、更新、仮想マイク | あり | 長さのわからない作業のバーを Segal が足す。値は作業中の状態の色で、どのテーマでも溝に対して 3:1 に届く |
| Toast | 部分的 | `toast` | `toast`、`place_toasts` | パネル、設定 | — | どの画面も `place_toasts` を呼ばないので、トーストは CPUI の既定の位置に出る |
| List | ある | `list` | 投影 | 設定（開発者ツールの設定の一覧） | — | |
| Scroll Area | ある | `scroll` | 投影 | パネル、設定の枠、設定 | — | |
| Separator | ある | `separator` | `separator` | モデルの取得、ランタイムの準備、ユーザーモデル | — | `separator` は領域の間の細い線を描く。CPUI の区切り線のままだと入力欄の縁の色になる |
| Field、Label | ある | `field`（未使用） | `setting_row`、`setting_row_with_focus`、`setting_row_with_lead`、`lead_description`、`RowDescription`、`section_header` | 設定の各ページ | あり | 画面が呼ぶのは `setting_row_with_focus` と、利用状況の送信の行、試せる機能のページの3つの機能、更新の「起動時に確認する」の `setting_row_with_lead`。素の `setting_row` は呼ばれていない。行のコントロールは行の説明を持つ（`RowDescription::row_description`。`scaled_switch` は `SwitchOptions::description`） |
| Card | 部分的 | `card` | `setting_group` | 設定の各ページ | あり | `setting_group` が設定用のカードを担う。汎用のカードは無い |
| Badge | 部分的 | `badge` | `restart_offer` の中だけ | 外観、設定（再起動の案内） | あり | 単独で使える Badge は無い |
| Alert | 部分的 | `alert` | `status_readout` | ほとんどのページ | — | 左端に状態の色の帯が付く `status_readout` が、ページ内の注意書きを担う。CPUI の alert は使っていない |
| Popover | 部分的 | `popover`、`overlay` | — | 設定の枠（検索の候補、広げたレール） | あり | 設定の枠がどちらも `overlay` で組んでいる |
| Command | 部分的 | — | — | 設定の枠（設定の検索） | — | 検索は画面の中で組んでいて、共有の部品になっていない |
| Skeleton | 部分的 | `skeleton` | 投影 | なし | — | 見た目は未確認 |
| Spinner | 部分的 | `spinner` | 投影 | なし | — | 見た目は未確認 |
| ChoiceCard | 無い | — | — | — | あり | |
| InlineConfirm | 無い | — | — | — | あり | |
| Kbd | 不要 | `kbd` | — | — | — | |
| Sheet、Drawer | 不要 | `sheet`、`drawer` | — | — | — | |
| Context Menu、Menubar | 不要 | `context_menu`、`menu_bar` | — | — | — | |
| Table、Data Table | 不要 | `table` | — | — | — | |
| Calendar、Date Picker | 不要 | `calendar`、`date_picker` | — | — | — | |
| Hover Card | 不要 | `hover_card` | — | — | — | |
| Avatar | 不要 | `avatar` | — | — | — | |
| Empty | 不要 | `empty` | — | — | — | |
| Resizable | 不要 | `resizable` | — | — | — | |
| Breadcrumb | 不要 | — | — | — | — | |
| Pagination | 不要 | — | — | — | — | |
| Chart | 不要 | —（`canvas`） | — | — | — | |
| Carousel | 不要 | — | — | — | — | |

CPUI には、ほかに数値の入力欄、色の選択、セグメントのコントロール、木構造の表示、並べ替えのできる一覧もある。どの画面も使っていないので、使う画面ができるまで表には入れない。

## ASTAROT 固有の部品

| 部品 | 状態 | Segal | 使っている画面 | 備考 |
|---|---|---|---|---|
| 状態の表示 | ある | `status_readout` | ほとんどのページ、VR のルートのパネル | |
| 再起動の案内 | ある | `restart_offer` | 外観、設定 | |
| 支援技術向けの名前付きのまとまり | ある | `group` | パネル | |
| レベルメーター | 部分的 | — | デバイスのページ、仮想マイク、パネル | 画面ごとに `canvas` で別々に描いている |
| 予測負荷のバー、リソースの表示 | 無い | — | — | CPUI の画面にはまだ無い |
| オーバーレイ | 部分的 | `SegalTheme`、`status_readout` | VR のルートのパネル（`native/ui-vr`） | 字幕のオーバーレイ（`native/overlay`）は CPUI も Segal も使っていない |

## CPUI 側の不足と Segal の補い

| 上流 | 2026-12-10 の状態 | 0.2.0 からの ASTAROT |
|---|---|---|
| [cpui#334](https://github.com/DEEIX-AI/cpui/issues/334) 同じフレームでの再配置と、復元の直後の最初のフレームを見分ける | 閉じた | 表示を切り替えるホットキーは、ウィンドウが最小化されているかを CPUI に聞く（`AppControl::is_window_minimized`）。フレームの時間からは推し量らない（`native/ui/src/hotkey_state.rs`）。`focus_when_shown` はこの Issue と関係ない |
| [cpui#336](https://github.com/DEEIX-AI/cpui/issues/336) コントロールに支援技術向けの説明を付ける | 閉じた | 見出しの印のようにキーボードで止まるラベルの i の印は、ラベルを名前にし、説明をアクセシブルな説明（`aria_description`）として伝える。設定の行で、キーボードのフォーカスを受けると行のツールチップを開くコントロールは、行の説明を同じように持つ（`RowDescription::row_description`。`scaled_switch` は `SwitchOptions::description`）。行の i の印は、Tauri 版と同じく支援技術に出さない。名前の下に1文を置く行のスイッチは、その文、詳しいことの順に伝える（`lead_description`） |
| [cpui#326](https://github.com/DEEIX-AI/cpui/issues/326) Windows で日本語が簡体字の字形で出る（[cpui#341](https://github.com/DEEIX-AI/cpui/pull/341)） | 閉じた。修正はマージ済み | `fonts.rs` は残す。アプリ自身のフォント（同梱の Noto Sans JP か、利用者が選んだもの）を先頭に置き、表示の言語によらず `cjk_language` を `ja` にする。CPUI 自身のフォールバックのためには要らなくなった |

3 件とも 2026-12-08 に閉じ、そのあとに CPUI 0.2.0 が公開された。[cpui#437〜#445の修正](https://github.com/DEEIX-AI/cpui/compare/v0.3.0...02e76a4)は0.3.0の公開後に入った。修正を含む版に上げるまでは、Tab移動、フォーカス、押せる範囲、ツールチップの対策を残す。
