# Segal theme for CPUI

[日本語版](#cpui-版-segal-のテーマ日本語版)

> The workspace builds the [Segal source and tests](../../../native/segal-cpui/) from [0ad916d](https://github.com/kein5/segal/tree/0ad916d69937f0c2c7a8d56dc9629dc8cf12629f) with its own CPUI dependency. Local React paths refer to the archived 0.8.x design.

This document describes how Segal for CPUI ([`segal-cpui`](../../../native/segal-cpui/)) gives a theme its colors: two scales of ten steps, the roles that each take one step, and the projection of the roles onto CPUI's theme. It is stage 2 of the plan to grow Segal into a shadcn/ui for CPUI, the completion of the theme projection. Stage 1 is the [component inventory](segal-inventory.md). The document also says how each of the ten rules of color that the stage follows is checked, and what CPUI does not let Segal set.

- Checked against: `main` at `f3522f1c8` (2026-12-11), with `cpui` pinned to `=0.2.0`, and the change that added this document
- Code: [`src/tokens.rs`](../../../native/segal-cpui/src/tokens.rs) (the scales, the roles and the projection), `themes.rs` (the scales of the presets and of the user's own colors), `widgets.rs` (themes scoped to one widget), `rules.rs` (the tests of the ten rules)
- Related documents: `DESIGN.md` "Colors", [ADR-021](../../adr/adr-021-native-ui-on-cpui.md), [component inventory](segal-inventory.md)

## Three layers

1. Two scales of ten steps, from 50 (the lightest) to 900 (the darkest). The brand scale comes from the theme's accent color, and the neutral scale from its base color, which gives the grounds, the greys, the text and the shadows their hue. In the default theme the steps are the stylesheet's tokens (`src-ui/views/app/_index_css/variables.css`). In any other theme they are the tokens the theme derivation gives, which is the Tauri app's derivation (`themes.rs`, tested against [`tests/data/theme_tokens.txt`](../../../native/segal-cpui/tests/data/theme_tokens.txt)), so the two apps have the same steps.
2. The roles of `SegalPalette`. A role names what a color is for, and takes one step of a scale, whole or at a fixed alpha. Only the colors that keep their meaning in every theme are outside the scales: warning, failed, the destructive fill, success and the four speakers.
3. The projection, `SegalTheme::to_cpui_theme`. Every color of CPUI's theme takes a role. A theme scoped to one widget in `widgets.rs` narrows a color where CPUI uses one color for several jobs.

A role drawn with an alpha (a tint) shows over its ground as `tint_over(tint, ground)` computes it: the two blended as the renderer draws them, not a new color.

## The scales

The default theme's steps, and the tokens they are:

| Step | Brand | Token | Neutral | Token |
|---|---|---|---|---|
| 50 | `#eee8fe` | `--primary_100_color` | `#fafafc` (Off-White) | `--dark_basic_text_color` |
| 100 | `#e2d9fe` | `--primary_150_color` | `#cfc4d6` | `--vox_secondary_text` |
| 200 | `#d9c8fc` | `--vox_focus` | `#aba0b5` | `--vox_description_text` |
| 300 | `#c8b0fa` | `--primary_250_color` | `#877a94` | `--vox_field_border` |
| 400 | `#b797f8` | `--vox_state_active` | `#4e3d5d` | `--vox_border` |
| 500 | `#a47af5` (Lilac) | `--primary_600_color` | `#3f2f4e` | `--dark_850_color` |
| 600 | `#9a70ea` | `--primary_700_color` | `#332341` | `--vox_surface` |
| 700 | `#7551be` | `--primary_750_color` | `#261633` (Dark Plum) | `--vox_canvas` |
| 800 | `#6644ad` | `--primary_800_color` | `#1c0f27` | `--vox_rail` |
| 900 | `#4e2888` | `--primary_900_color` | `#12081a` | `--dark_1000_color` |

## The roles

| Role | Step | What it is for |
|---|---|---|
| `canvas` | Neutral 700 | The main ground of a window |
| `rail` | Neutral 800 | The navigation rail and the tooltips |
| `surface` | Neutral 600 | Fields, groups and menus |
| `surface_elevated` | Neutral 500 | A surface raised over the surface: the selected tab, a toggle that is on, the default button |
| `dialog` | Neutral 500 | The ground of a modal dialog |
| `track`, `secondary_hover` | Neutral 400 | The groove of a progress bar or a meter; the fill under the pointer in lists |
| `border` | Neutral 400 | The hairline between regions, which may stay below 3:1 |
| `field_border`, `dialog_border` | Neutral 300 | The edge of a field and of every outlined control; the edge of a dialog |
| `text`, `secondary_text`, `description_text` | Neutral 50, 100, 200 | The three tiers of text |
| `on_primary` | Neutral 700 | Text on the brand fills, made darker in its hue in a theme whose fills need it |
| `on_danger`, `on_success` | Neutral 50, 900 | Text on the destructive fill and on the success fill |
| `primary`, `primary_hover`, `primary_active` | Brand 500, 400, 600 | The primary action at rest, under the pointer and pressed |
| `selected` | Brand 900 | The selected page of a navigation rail |
| `focus` | Brand 200 | The keyboard focus |
| `state_active`, `readout_rule` | Brand 400, 500 | The active state's text, the rule of a readout |
| `highlight_tint`, `selection` | Brand 500 at 16% and 27% | The tint of an active readout; selected text |
| `state_warning`, `state_failed` | Kept (`#d4a162`, `#e4938e`) | Warning and failed text and marks; the failed color is also the words of a destructive action |
| `warning_tint`, `failed_tint` | Kept, at 15% | The tints of a warning and a failed readout |
| `danger`, `danger_active` | Kept (`#bb4448`, `#9c3938`) | The title bar's close button under the pointer and pressed |
| `success`, `speaker_a` to `speaker_d` | Kept | Success (speaker C's color) and the four speakers, whose lightness alone moves in a theme |
| `shadow`, `scrim` | Neutral 900 at 60% and 67% | The shadow under a popover; the dimming under a dialog |

## The projection

| CPUI's color | Role | Where CPUI draws it |
|---|---|---|
| `background` | `canvas` | The window |
| `foreground` | `text` | Text, and the words of the outline and ghost buttons |
| `surface` | `surface` | Fields, the outline button at rest, popovers, toasts |
| `muted` | `secondary_hover` | The fill under the pointer (menu, list and fold rows, the outline and ghost buttons, a toggle), and the groove of a slider |
| `muted_foreground` | `description_text` | Placeholders, icons and descriptions |
| `border` | `field_border` | A field's edge at rest, separators, the edges of panels and toasts |
| `border_strong` | `field_border` | The outline button's edge, a checkbox's or a radio's edge while off, a field's edge under the pointer, the track of a switch while off |
| `accent`, `accent_hover`, `accent_active` | `primary`, `primary_hover`, `primary_active` | The primary button, checked marks, a switch that is on, a slider's value |
| `accent_foreground` | `on_primary` | Text and marks on the accent |
| `secondary`, `secondary_foreground` | `surface_elevated`, `text` | The default button, and a toggle that is on |
| `danger`, `danger_hover`, `danger_active` | `state_failed` | Error text, an invalid field's edge and ring, a menu's danger rows, a required field's mark; also CPUI's filled danger button, which ASTAROT does not draw |
| `danger_foreground`, `warning_foreground` | `on_primary` | Text on the failed and warning colors, such as the app's badge |
| `success`, `success_foreground` | `success`, `on_success` | Success marks |
| `warning` | `state_warning` | Warning marks |
| `ring` | `focus` at 55% | The 3 px focus ring, which still reaches 3:1 on every ground |
| `shadow`, `scrim`, `selection` | `shadow`, `scrim`, `selection` | |
| `tooltip`, `tooltip_foreground` | `rail`, `text` | Tooltips |

The themes scoped to one widget:

| Function | What it changes |
|---|---|
| `separator` | `border` to `border`: the quiet hairline between regions, where CPUI's separator would take the field's edge |
| `danger_theme`, `danger_button` | `foreground` to `state_failed`, `muted` to `canvas`: the outline button with red words. Under the pointer its fill sinks to the canvas, as the destructive confirmation's does, so that the red words still reach 4.5:1 when CPUI lightens the fill 6% toward them while it is pressed. From the raised surface, where the Tauri app's danger button goes under the pointer, they would fall below 4.5:1 in some themes. The panel's stop speech, stop all in the VR UI's routes window and the removal of a model of the user's own use it |
| `idle_danger_theme`, `DangerButton::idle` | `danger_theme` with the words, the edge and the fill at half strength (`disabled_opacity`), and the same fill under the pointer: the danger button while a press would do nothing. The panel's stop speech uses it while there is nothing to stop or a stop is being answered, and stop all in the VR UI's routes window while no route runs, as the Tauri app draws them. The button stays enabled, so it keeps its place in the Tab order and its tooltip |
| `confirm_dialog` (destructive) | `danger` to `dialog`, `danger_hover` to `surface`, `danger_active` to `canvas`, `danger_foreground` to `state_failed`: the confirming button is red words on the dialog's ground |
| `dialog` | `surface` to `dialog`, `border` to `dialog_border`, no shadow |
| `sidebar_item`, `sidebar_entry`, `sidebar_action` | `muted` to `selected`, `muted_foreground` to `secondary_text` |
| `fold`, `combobox` | `muted` to `secondary_hover`; the combobox's field edge lightens to `description_text` under the pointer |
| `progress` | `muted` to `track`, `accent` to the tone's color: `state_active`, `state_warning` or `state_failed` |
| `tabs` | `surface` to `surface_elevated` (the selected tab), no fill under the pointer, `muted_foreground` to `secondary_text` |

## The ten rules and their checks

The tests are in [`src/rules.rs`](../../../native/segal-cpui/src/rules.rs) unless another file is named. Each runs over the six presets and over the sweep of the user's own colors (33 × 33 pairs, the Vitest sweep of `themes.test.ts`), and a failure lists every theme and pair that falls short.

| Rule | How Segal keeps it | Test |
|---|---|---|
| 1. One brand color | The brand scale comes from the accent alone. In CPUI's theme only the primary action's three fills, the focus ring and the text selection take a brand step | `the_brand_color_is_one_and_it_is_the_one_clicked` |
| 2. 60-30-10 | The grounds that cover most of a screen have at most half the accent's chroma in every preset. The shares on the screens are below | `the_grounds_are_quiet_beside_the_accent` |
| 3. Ten steps from 50 to 900, no color made on the spot | Every scale gets darker step by step. Every role is a step or a kept color, every color of CPUI's theme is a role, and the kit's widgets write no color: outside the tokens, a color is blended only between two roles while a hover eases in | `every_scale_has_ten_steps_from_light_to_dark`, `every_role_is_a_step_of_a_scale_or_a_kept_color`, `every_color_cpui_draws_is_a_role`, `the_widgets_make_no_color_of_their_own` |
| 4. Names say the role, not the look | No role is named for a color or a lightness | `every_role_is_named_for_what_it_does` |
| 5. One color is clicked | The accent fills only what is pressed. The brand also marks the selected page, the active state and its readout (`DESIGN.md` "Colors"), which the test lists as the whole of its other uses. A destructive action is red words on no fill, never a red fill | Rule 1's test; `stop_is_red_words_on_no_fill_while_there_is_something_to_stop` (`native/ui/tests/control_panel.rs`); `a_question_starts_on_cancel_and_answers_from_the_keyboard` (`widgets.rs`) |
| 6. Every state is designed | The primary fill lightens under the pointer and darkens when pressed. The grounds, the raised fill (a toggle that is on) and the fill under the pointer are four looks. The focus ring is not the fill. Disabled is half strength | `every_state_has_its_own_look` |
| 7. Dark is not the light theme turned over | Every theme is dark. A layer nearer the user is lighter (rail, canvas, surface, raised), and the shadow is darker than every ground. The canvas is not black, and the presets' text is not pure white | `every_theme_is_dark_and_its_layers_rise_toward_the_light` |
| 8. Body text reaches 4.5:1 | Every pair of text and ground that CPUI and the kit draw, the tinted readouts and the red words included | `text_reaches_4_5_on_every_ground_it_stands_on`; the palette's own contrasts in `themes.rs` and `tokens.rs` |
| 9. Color is never the only sign | Edges, marks, the focus ring and a progress bar's value reach 3:1 on what is beside them. The screens say a state in words or a shape as well: a readout has words, a toast in a tone has the tone's icon, the restart offer's badge says what it means, a switch moves its knob, and mute says its state to assistive technology | `edges_marks_and_the_focus_reach_3_on_what_is_beside_them`; `mute_shows_the_reported_mute_and_asks_for_the_toggle` (`control_panel.rs`) |
| 10. Greys and shadows carry the brand's hue | The neutral scale has the base color's hue, the shadow and the scrim are neutral 900 rather than black, and a preset's base color is within 20 degrees of its accent's hue | `the_greys_and_the_shadows_carry_the_base_hue` |

One pair is left out of rule 8 on purpose: `muted_foreground` on `muted` (3.9:1 in the default theme). CPUI draws it only for a menu item's description or shortcut and for the chosen values of a combobox that takes several. ASTAROT uses neither, and the fold and the sidebar scope the pair to one that reaches 4.5:1.

## The 60-30-10 shares on the screens

Measured on the five pictures listed below from the settings window snapshots that `the_frame_is_drawn_for_a_look` (`native/ui/tests/settings_frame.rs`) writes, 870 × 654 px, with the packaged Noto Sans JP alone and no system font. Each pixel is sorted by its OKLCH color: chroma over 0.09 is the accent, lightness under 0.25 the canvas and the rail, under 0.42 the surfaces and the edges, and the rest the text.

| Picture | Accent | Canvas and rail | Surfaces and edges | Text |
|---|---|---|---|---|
| `frame-en-appearance` | 1.5% | 44.0% | 51.1% | 3.4% |
| `frame-en-uses` | 1.4% | 37.9% | 54.0% | 6.8% |
| `frame-ja-hotkeys-pending` | 1.5% | 63.3% | 32.3% | 2.9% |
| `frame-ja-search` | 0.1% | 24.6% | 68.7% | 6.5% |
| `frame-ja-translation` | 1.3% | 35.2% | 58.1% | 5.3% |

The two neutral classes share the 60 and the 30 between them, and the accent stays well under its 10. This stage moved no share by more than 0.3 points.

## What this stage changed in CPUI's look

- The outline buttons' edge, the edge of a checkbox or a radio while off, and the track of a switch while off take the field border (`#877a94`, 3.6:1 on the surface), as `DESIGN.md` asks of every outlined control. They had `#584767` (1.7:1). A switch that is off looks lighter.
- The fill under the pointer (`muted`) is `#4e3d5d`, a step lighter than a toggle that is on (`#3f2f4e`). The two were the same color.
- CPUI's danger color is the failed color (`#e4938e`), which reads as text on every ground. Error text in `#bb4448` was 2.8:1 on the surface.
- Stop speech on the panel, stop all in the VR UI's routes window, the removal of a model of the user's own and a destructive confirmation are red words on no fill.
- Merged onto the scales: the dialog's ground (`#382745` to `#3f2f4e`), its edge (`#988ba5` to `#877a94`), the groove of a progress bar (`#463655` to `#4e3d5d`), the primary fill under the pointer (`#b897f7` to `#b797f8`), and the shadow (black to `#12081a`). The title bar's hairline, the settings list's stripes and its selected row, and the readouts' tints are roles instead of mixes. The separators on the model downloads, runtime setup and user models pages are the quiet hairline (`#4e3d5d`) instead of the field border.
- A progress bar's value is the active state's color (`#b797f8`) instead of the primary fill. The Tauri app's bar is `--primary_500_color` (`#b08bf6`), which lies between the two.
- `DESIGN.md` "Colors" records the colors merged onto the scales, the progress bar's value and the danger button under the pointer as where the CPUI screens differ from the Tauri app (decided on 2026-12-11).

## What CPUI does not let Segal set

| In CPUI 0.2.0 | Effect | What Segal does |
|---|---|---|
| The knob of a switch that is off is white in every theme; on, it takes the accent's text color (`paint.rs`) | The off knob reaches 3:1 on its track, but it is not a step and has no hue of the base (rule 10). The Tauri app's off knob is `--dark_300_color` (`#e0dbe6`). On, both apps draw the knob in the text color of the primary fill (Dark Plum in the default theme) | Nothing. The tests check both knobs on their tracks |
| A switch's track is 36 × 20 px at any scaling, and only the track and its words take the pointer | At 200% the switch takes a quarter of the target it would if it scaled (impeccable critique P2 #13) | `scaled_switch` stands it in a box as large as the track would be at the scaling, and a press in the box toggles it |
| A slider is 16 px tall at any scaling, its thumb too | Its target does not grow taller with the scaling | Nothing: a press beside the slider cannot give it a value. Recorded in the [inventory](segal-inventory.md) |
| One color (`border_strong`) is the outline button's edge, a field's edge under the pointer and the track of a switch while off | A field's edge does not change under the pointer, except in the combobox, which scopes it | The color is the field border, which every one of those jobs can take |
| CPUI mixes some fills itself: the default button 5% and 10% toward its text under the pointer and pressed, the outline and ghost buttons 6% toward their text when pressed, and the sidebar's selection at half strength under the pointer | These fills are not steps of a scale | Each lies between two roles; left as CPUI draws it |
| The outline button rests on `surface`, not on no fill | The Tauri app's quiet and danger buttons have no fill | Left as CPUI draws it |
| CPUI's filled danger button has no edge, and its three states take three colors of the theme | The destructive confirmation's button has no edge | `confirm_dialog` scopes the three colors to three grounds |
| A disabled widget takes neither the pointer nor a Tab stop (`ui.rs`) | A button disabled while it has nothing to do loses its tooltip, which `DESIGN.md` asks the stop to keep | `idle_danger_theme` draws the half strength on a button that stays enabled; the caller ignores the press |

---

# CPUI 版 Segal のテーマ（日本語版）

> [Segalの部品と試験](../../../native/segal-cpui/)は[0ad916d](https://github.com/kein5/segal/tree/0ad916d69937f0c2c7a8d56dc9629dc8cf12629f)から取り込みました。CPUIの版はワークスペースで指定します。Reactのパスは0.8.xの設計記録です。

この文書は、CPUI 版の Segal（[`segal-cpui`](../../../native/segal-cpui/)）がテーマに色を与えるしくみを説明します。しくみは、10段の階調が2つ、それぞれが1つの段を取る役割、そして役割から CPUI のテーマへの投影からなります。Segal を CPUI 向けの shadcn/ui に育てる計画の第2段、テーマ投影の完成にあたります。第1段は[部品の棚卸し](segal-inventory.md)です。この段が従う10の色の決まりをそれぞれどう確かめるか、CPUI が Segal に決めさせない部分も、この文書に書きます。

- 照合した版: `main` の `f3522f1c8`（2026-12-11）、`cpui` は `=0.2.0` に固定。この文書を足した変更を含む
- コード: [`src/tokens.rs`](../../../native/segal-cpui/src/tokens.rs)（階調、役割、投影）、`themes.rs`（プリセットと利用者の色の階調）、`widgets.rs`（1つの部品に絞ったテーマ）、`rules.rs`（10の決まりの試験）
- 関連する文書: `DESIGN.md` の「Colors」、[ADR-021](../../adr/adr-021-native-ui-on-cpui.md)、[部品の棚卸し](segal-inventory.md)

## 3つの層

1. 10段の階調が2つあります。段は 50（いちばん明るい）から 900（いちばん暗い）までです。brand の階調はテーマのアクセント色から、neutral の階調はベース色から作ります。地、灰色、文字、影の色相はベース色から来ます。既定のテーマでは、段はスタイルシートのトークン（`src-ui/views/app/_index_css/variables.css`）そのものです。ほかのテーマでは、テーマの導出が出すトークンを使います。この導出は Tauri 版のアプリと同じもので（`themes.rs`、[`tests/data/theme_tokens.txt`](../../../native/segal-cpui/tests/data/theme_tokens.txt) と照合）、2つのアプリの段は同じになります。
2. `SegalPalette` の役割です。役割は色を何に使うかを名前にし、階調の1つの段を、そのままか決まった透明度で取ります。階調の外にあるのは、どのテーマでも意味を変えない色だけです。警告、失敗、破壊的な操作の塗り、成功、4人の話者の色がそれにあたります。
3. 投影（`SegalTheme::to_cpui_theme`）です。CPUI のテーマの色は、どれも1つの役割を取ります。CPUI が1つの色をいくつもの仕事に使うところは、`widgets.rs` で1つの部品に絞ったテーマが色を狭めます。

透明度を付けて描く役割（色を薄く敷くもの）は、下地の上で `tint_over(tint, ground)` が計算する色に見えます。描画の際に2つの色を重ねた結果であり、新しい色を作るのではありません。

## 階調

既定のテーマの段と、そのもとのトークンです。

| 段 | brand | トークン | neutral | トークン |
|---|---|---|---|---|
| 50 | `#eee8fe` | `--primary_100_color` | `#fafafc`（Off-White） | `--dark_basic_text_color` |
| 100 | `#e2d9fe` | `--primary_150_color` | `#cfc4d6` | `--vox_secondary_text` |
| 200 | `#d9c8fc` | `--vox_focus` | `#aba0b5` | `--vox_description_text` |
| 300 | `#c8b0fa` | `--primary_250_color` | `#877a94` | `--vox_field_border` |
| 400 | `#b797f8` | `--vox_state_active` | `#4e3d5d` | `--vox_border` |
| 500 | `#a47af5`（Lilac） | `--primary_600_color` | `#3f2f4e` | `--dark_850_color` |
| 600 | `#9a70ea` | `--primary_700_color` | `#332341` | `--vox_surface` |
| 700 | `#7551be` | `--primary_750_color` | `#261633`（Dark Plum） | `--vox_canvas` |
| 800 | `#6644ad` | `--primary_800_color` | `#1c0f27` | `--vox_rail` |
| 900 | `#4e2888` | `--primary_900_color` | `#12081a` | `--dark_1000_color` |

## 役割

| 役割 | 段 | 使い道 |
|---|---|---|
| `canvas` | neutral 700 | ウィンドウの地 |
| `rail` | neutral 800 | ナビゲーションのレールとツールチップ |
| `surface` | neutral 600 | 入力欄、グループ、メニュー |
| `surface_elevated` | neutral 500 | 面の上に一段上げた面。選んだタブ、オンのトグル、既定のボタン |
| `dialog` | neutral 500 | モーダルのダイアログの地 |
| `track`、`secondary_hover` | neutral 400 | 進捗バーやメーターの溝。一覧でポインターの下にある行の塗り |
| `border` | neutral 400 | 領域の間の細い線。3:1 未満で構いません |
| `field_border`、`dialog_border` | neutral 300 | 入力欄と、輪郭で描くすべての操作部品の縁。ダイアログの縁 |
| `text`、`secondary_text`、`description_text` | neutral 50、100、200 | 文字の3つの段 |
| `on_primary` | neutral 700 | brand の塗りの上の文字。塗りに合わせて、同じ色相のまま暗くするテーマもあります |
| `on_danger`、`on_success` | neutral 50、900 | 破壊的な操作の塗りと、成功の塗りの上の文字 |
| `primary`、`primary_hover`、`primary_active` | brand 500、400、600 | 主な操作の通常、ポインターの下、押したとき |
| `selected` | brand 900 | ナビゲーションのレールで選んでいるページ |
| `focus` | brand 200 | キーボードのフォーカス |
| `state_active`、`readout_rule` | brand 400、500 | 作業中の状態の文字、表示欄の左の線 |
| `highlight_tint`、`selection` | brand 500 の 16% と 27% | 作業中の表示欄に敷く色、選んだ文字 |
| `state_warning`、`state_failed` | 固定（`#d4a162`、`#e4938e`） | 警告と失敗の文字と印。失敗の色は、破壊的な操作の文字にも使います |
| `warning_tint`、`failed_tint` | 固定の色の 15% | 警告と失敗の表示欄に敷く色 |
| `danger`、`danger_active` | 固定（`#bb4448`、`#9c3938`） | タイトルバーの閉じるボタンの、ポインターの下と押したときの塗り |
| `success`、`speaker_a`〜`speaker_d` | 固定 | 成功（話者 C の色）と4人の話者の色。テーマによって変わるのは明度だけです |
| `shadow`、`scrim` | neutral 900 の 60% と 67% | ポップオーバーの影、ダイアログの下を暗くする色 |

## 投影

| CPUI の色 | 役割 | CPUI が描くところ |
|---|---|---|
| `background` | `canvas` | ウィンドウ |
| `foreground` | `text` | 文字、輪郭だけのボタンと枠のないボタンの文字 |
| `surface` | `surface` | 入力欄、通常の状態の輪郭のボタン、ポップオーバー、通知 |
| `muted` | `secondary_hover` | ポインターの下の塗り（メニュー、一覧、折りたたみの行、輪郭のボタン、枠のないボタン、トグル）、スライダーの溝 |
| `muted_foreground` | `description_text` | 入力欄の例、アイコン、説明 |
| `border` | `field_border` | 通常の状態の入力欄の縁、区切り線、パネルと通知の縁 |
| `border_strong` | `field_border` | 輪郭のボタンの縁、オフのチェックボックスとラジオボタンの縁、ポインターの下の入力欄の縁、オフのスイッチのトラック |
| `accent`、`accent_hover`、`accent_active` | `primary`、`primary_hover`、`primary_active` | 主なボタン、チェックの印、オンのスイッチ、スライダーの値 |
| `accent_foreground` | `on_primary` | アクセントの上の文字と印 |
| `secondary`、`secondary_foreground` | `surface_elevated`、`text` | 既定のボタン、オンのトグル |
| `danger`、`danger_hover`、`danger_active` | `state_failed` | エラーの文字、正しくない入力欄の縁と輪、メニューの危険な行、必須の印。CPUI の塗りつぶしの danger ボタンにも使いますが、ASTAROT はそのボタンを描きません |
| `danger_foreground`、`warning_foreground` | `on_primary` | 失敗と警告の色の上の文字。アプリのバッジなど |
| `success`、`success_foreground` | `success`、`on_success` | 成功の印 |
| `warning` | `state_warning` | 警告の印 |
| `ring` | `focus` の 55% | 3 px のフォーカスの輪。どの地の上でも 3:1 に届きます |
| `shadow`、`scrim`、`selection` | `shadow`、`scrim`、`selection` | |
| `tooltip`、`tooltip_foreground` | `rail`、`text` | ツールチップ |

1つの部品に絞ったテーマは次のとおりです。

| 関数 | 変えるもの |
|---|---|
| `separator` | `border` を `border` に。領域の間の控えめな線にします。CPUI の区切り線のままだと入力欄の縁の色になります |
| `danger_theme`、`danger_button` | `foreground` を `state_failed` に、`muted` を `canvas` に。赤い文字の輪郭のボタンです。ポインターの下では、取り消せない操作の確認のボタンと同じく、塗りが地の色に沈みます。押している間、CPUI は塗りを文字の色へ 6% 寄せますが、そのときも赤い文字は 4.5:1 に届きます。Tauri 版の danger ボタンのようにポインターの下で一段上げた面にすると、テーマによっては 4.5:1 を下回ります。パネルの「読み上げを停止」、VR UI の経路のウィンドウの「すべて停止」、自分のモデルの削除が使います |
| `idle_danger_theme`、`DangerButton::idle` | `danger_theme` の文字、縁、塗りを半分の強さ（`disabled_opacity`）にし、ポインターの下でも塗りを変えません。押しても何も起きない間の danger ボタンです。パネルの「読み上げを停止」は止めるものがない間と止める要求に答えを待つ間に、VR UI の経路のウィンドウの「すべて停止」はどの経路も動いていない間に使います。Tauri 版の描き方と同じです。ボタンは使える状態のままなので、Tab の順番の中の位置とツールチップを保ちます |
| `confirm_dialog`（取り消せない操作） | `danger` を `dialog` に、`danger_hover` を `surface` に、`danger_active` を `canvas` に、`danger_foreground` を `state_failed` に。確定のボタンは、ダイアログの地の上の赤い文字になります |
| `dialog` | `surface` を `dialog` に、`border` を `dialog_border` に。影はなし |
| `sidebar_item`、`sidebar_entry`、`sidebar_action` | `muted` を `selected` に、`muted_foreground` を `secondary_text` に |
| `fold`、`combobox` | `muted` を `secondary_hover` に。コンボボックスの縁は、ポインターの下で `description_text` まで明るくなります |
| `progress` | `muted` を `track` に、`accent` を状態の色（`state_active`、`state_warning`、`state_failed`）に |
| `tabs` | `surface` を `surface_elevated` に（選んだタブ）。ポインターの下の塗りはなし。`muted_foreground` を `secondary_text` に |

## 10の決まりとその確かめ方

ほかのファイルの名前を書いていない試験は [`src/rules.rs`](../../../native/segal-cpui/src/rules.rs) にあります。どの試験も、6つのプリセットと、利用者の色の掃引（33 × 33 の組。`themes.test.ts` の Vitest の掃引と同じ）で流します。落ちたときは、届かなかったテーマと組をすべて挙げます。

| 決まり | Segal の守り方 | 試験 |
|---|---|---|
| 1. ブランド色は1つ | brand の階調はアクセント色だけから作ります。CPUI のテーマで brand の段を取るのは、主な操作の3つの塗り、フォーカスの輪、文字の選択だけです | `the_brand_color_is_one_and_it_is_the_one_clicked` |
| 2. 60-30-10 の配分 | 画面の大部分を覆う地の彩度は、どのプリセットでもアクセントの半分以下です。画面での割合は下にあります | `the_grounds_are_quiet_beside_the_accent` |
| 3. 50〜900 の10段の階調。その場で色を作らない | どの階調も段ごとに暗くなります。どの役割も段か固定の色で、CPUI のテーマの色はどれも役割です。キットの部品は色を書きません。トークンの外で色を混ぜるのは、ポインターが乗ったときの変化の途中で2つの役割の間をつなぐときだけです | `every_scale_has_ten_steps_from_light_to_dark`、`every_role_is_a_step_of_a_scale_or_a_kept_color`、`every_color_cpui_draws_is_a_role`、`the_widgets_make_no_color_of_their_own` |
| 4. 名前は見た目ではなく役割で付ける | 色の名前や明るさで名付けた役割はありません | `every_role_is_named_for_what_it_does` |
| 5. クリックできる色は1つ | アクセントで塗るのは押すものだけです。brand は、選んでいるページ、作業中の状態、その表示欄にも使います（`DESIGN.md` の「Colors」）。試験は、これをほかの使い道のすべてとして挙げます。破壊的な操作は塗りのない赤い文字で、赤い塗りにはしません | 決まり1の試験、`stop_is_red_words_on_no_fill_while_there_is_something_to_stop`（`native/ui/tests/control_panel.rs`）、`a_question_starts_on_cancel_and_answers_from_the_keyboard`（`widgets.rs`） |
| 6. 状態は全部設計する | 主な塗りは、ポインターの下で明るく、押すと暗くなります。地、一段上げた塗り（オンのトグル）、ポインターの下の塗りは4つの見た目に分かれます。フォーカスの輪は塗りとは別の色です。使えない状態は半分の濃さです | `every_state_has_its_own_look` |
| 7. ダークモードは反転ではない | どのテーマも暗い色です。利用者に近い層ほど明るく（レール、地、面、一段上げた面の順）、影はどの地よりも暗くなります。地は黒ではなく、プリセットの文字は純粋な白ではありません | `every_theme_is_dark_and_its_layers_rise_toward_the_light` |
| 8. 本文の文字はコントラスト 4.5:1 以上 | CPUI とキットが描く文字と地のすべての組。色を敷いた表示欄と赤い文字も含みます | `text_reaches_4_5_on_every_ground_it_stands_on`、`themes.rs` と `tokens.rs` のパレットのコントラストの試験 |
| 9. 色だけで伝えない | 縁、印、フォーカスの輪、進捗バーの値は、隣の色に対して 3:1 に届きます。画面は状態を言葉か形でも伝えます。表示欄には言葉があり、状態の付いた通知にはその状態のアイコンがあり、再起動の案内のバッジは意味を言葉で言い、スイッチはつまみが動き、ミュートは状態を支援技術に伝えます | `edges_marks_and_the_focus_reach_3_on_what_is_beside_them`、`mute_shows_the_reported_mute_and_asks_for_the_toggle`（`control_panel.rs`） |
| 10. グレーと影にはブランドの色味を含める | neutral の階調はベース色の色相を持ちます。影と暗幕は黒ではなく neutral 900 です。プリセットのベース色の色相は、アクセントの色相から 20 度以内です | `the_greys_and_the_shadows_carry_the_base_hue` |

決まり8から、わざと1つの組を外しています。`muted` の上の `muted_foreground`（既定のテーマで 3.9:1）です。CPUI がこの組を描くのは、メニューの項目の説明とショートカット、いくつも選べるコンボボックスの選んだ値だけです。ASTAROT はどちらも使いません。折りたたみとサイドバーは、この組を 4.5:1 に届く組に絞っています。

## 画面での 60-30-10 の割合

`the_frame_is_drawn_for_a_look`（`native/ui/tests/settings_frame.rs`）が書き出す設定ウィンドウの画像のうち、下の表の5枚で測りました。大きさは 870 × 654 px で、文字は同梱の Noto Sans JP だけで描き、OS のフォントは使っていません。画素は OKLCH の色で分けました。彩度が 0.09 を超えるものをアクセント、明度が 0.25 未満を地とレール、0.42 未満を面と縁、残りを文字としています。

| 画像 | アクセント | 地とレール | 面と縁 | 文字 |
|---|---|---|---|---|
| `frame-en-appearance` | 1.5% | 44.0% | 51.1% | 3.4% |
| `frame-en-uses` | 1.4% | 37.9% | 54.0% | 6.8% |
| `frame-ja-hotkeys-pending` | 1.5% | 63.3% | 32.3% | 2.9% |
| `frame-ja-search` | 0.1% | 24.6% | 68.7% | 6.5% |
| `frame-ja-translation` | 1.3% | 35.2% | 58.1% | 5.3% |

60 と 30 は、2つの neutral の分類が分け合っています。アクセントは 10 を大きく下回ります。この段で動いた割合は、どれも 0.3 ポイント以内です。

## この段で変わった CPUI の見た目

- 輪郭のボタンの縁、オフのチェックボックスとラジオボタンの縁、オフのスイッチのトラックは、入力欄の枠線の色（`#877a94`、面の上で 3.6:1）になりました。`DESIGN.md` が輪郭で描くすべての操作部品に求める色です。以前は `#584767`（1.7:1）でした。オフのスイッチは明るく見えます。
- ポインターの下の塗り（`muted`）は `#4e3d5d` で、オンのトグル（`#3f2f4e`）より一段明るくなりました。以前は同じ色でした。
- CPUI の danger の色は失敗の色（`#e4938e`）になり、どの地の上でも文字として読めます。`#bb4448` のエラーの文字は、面の上で 2.8:1 でした。
- パネルの「読み上げを停止」、VR UI の経路のウィンドウの「すべて停止」、自分のモデルの削除、取り消せない操作の確認は、塗りのない赤い文字になりました。
- 階調にまとめた色: ダイアログの地（`#382745` から `#3f2f4e`）、その縁（`#988ba5` から `#877a94`）、進捗バーの溝（`#463655` から `#4e3d5d`）、ポインターの下の主な塗り（`#b897f7` から `#b797f8`）、影（黒から `#12081a`）。タイトルバーの細い線、設定の一覧の縞と選んだ行、表示欄に敷く色は、混ぜた色をやめて役割を使います。モデルの取得、ランタイムの準備、ユーザーモデルのページの区切り線は、入力欄の枠線の色をやめて、控えめな細い線の色（`#4e3d5d`）になりました。
- 進捗バーの値は、主な塗りではなく作業中の状態の色（`#b797f8`）になりました。Tauri 版のバーは `--primary_500_color`（`#b08bf6`）で、2つの間の色です。
- 階調にまとめた色、進捗バーの値、ポインターの下の danger ボタンの塗りは、CPUI の画面が Tauri 版と違うところとして `DESIGN.md` の「Colors」に書きました（2026-12-11 の決定）。

## CPUI が Segal に決めさせない部分

| CPUI 0.2.0 の挙動 | 影響 | Segal の対応 |
|---|---|---|
| オフのスイッチのつまみは、どのテーマでも白。オンのときはアクセントの上の文字の色を取る（`paint.rs`） | オフのつまみはトラックの上で 3:1 に届きますが、階調の段ではなく、ベースの色相も持ちません（決まり10）。Tauri 版のオフのつまみは `--dark_300_color`（`#e0dbe6`）です。オンのつまみは、どちらのアプリでも主な塗りの上の文字の色（既定のテーマでは Dark Plum）です | なし。試験は、オンとオフの両方のつまみをトラックの上で確かめます |
| スイッチのトラックは UI の拡大率によらず 36 × 20 px で、ポインターを受けるのはトラックとその文字だけ | 200% では、拡大した場合の4分の1の範囲しか押せない（impeccable の批評の P2 #13） | `scaled_switch` が、その倍率でトラックが取るはずの大きさの箱にスイッチを置き、箱の中を押せば切り替える |
| スライダーは拡大率によらず高さ 16 px で、つまみも同じ | 押せる範囲が拡大率に合わせて高くならない | なし。スライダーの横を押しても値を決められないため。[棚卸し](segal-inventory.md)に記録済み |
| 1つの色（`border_strong`）が、輪郭のボタンの縁、ポインターの下の入力欄の縁、オフのスイッチのトラックを兼ねる | 入力欄の縁はポインターの下で変わりません。コンボボックスだけは絞ったテーマで変えます | どの仕事にも使える入力欄の枠線の色にしています |
| CPUI がいくつかの塗りを自分で混ぜる。既定のボタンはポインターの下で文字の色へ 5%、押すと 10%、輪郭のボタンと枠のないボタンは押すと文字の色へ 6%、サイドバーはポインターの下で選択の色を半分の濃さで描く | これらの塗りは階調の段ではありません | どれも2つの役割の間の色です。CPUI の描くままにしています |
| 輪郭のボタンは塗りなしではなく `surface` の上に描く | Tauri 版の quiet と danger のボタンには塗りがありません | CPUI の描くままにしています |
| CPUI の塗りつぶしの danger ボタンには縁がなく、3つの状態はテーマの3つの色を取る | 取り消せない操作の確認のボタンには縁がありません | `confirm_dialog` が3つの色を3つの地に絞っています |
| 使えなくした部品は、ポインターも Tab の止まる場所も受けない（`ui.rs`） | することがない間に使えなくしたボタンは、ツールチップも失います。`DESIGN.md` は停止のボタンにツールチップを残すよう求めています | `idle_danger_theme` は、使える状態のままのボタンを半分の強さで描きます。押されても、呼ぶ側が何もしません |
