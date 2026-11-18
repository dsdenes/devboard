# Discover skill header — component requirements

| Need | Decision | OpenUI entry | Storybook story | Data/state requirements | Accessibility | Token needs |
|---|---|---|---|---|---|---|
| Leading identity | Compose | none; `.panel__title` + `.discover-skill__path` inline-code chip in `app.css` | `design-system.stories.ts` covers the panel header | `activeSkill`; renders `<skill>` and `/SKILL.md`; full path as `title`; ellipsizes inside the chip | `<h2>` names the file | `mono`, `foreground`, `muted-foreground` |
| Chrome band | Compose | none; `.discover-skill__header` | — | Always rendered around the header row | Carries no meaning of its own | `surface-raised`, `border` |
| State dot | Compose | none; `.discover-skill__state-dot` | — | 6px dot on the tone of the state it names | `aria-hidden`; the word states the state | `success`, `warning`, `error`, `muted-foreground` |
| State word | Compose | none; `.discover-skill__state` pill with `.discover-skill__state-word` | — | `Not generated yet`, `generated`, `edited`, `Live file missing`; tone muted, success, warning, error | Always a word; color never alone | `success-surface`, `warning-surface`, `error-surface`, `secondary` |
| Read-only body | Compose | none; `.discover-skill__body` + `.discover-skill__text` | — | `discover.skillText(activeSkill)`: the live file's bytes, or the generated baseline while the live file is missing | `<pre>` with `aria-label` naming the skill; no editing affordance | `background`, `mono` |
| Pending notice | Compose | none; `.discover-skill__pending` | — | Rendered only for `pending`; names the Start control above | Plain paragraph inside the panel | `muted-foreground` |

## Component details

### Header row

- Decision: compose from the shipped panel header, title, path chip, and the state pill on the
  level-2 `surface-raised` band.
- Why this decision: the band gives the panel chrome a surface distinct from the pane, the 44px
  row gives the path chip its full line, and the pill pairs the dot with the existing state word
  instead of adding a label.
- Real API: `.panel__header.discover-skill__header` plus `.discover-skill__identity`,
  `.discover-skill__title`, `.discover-skill__path`, `.discover-skill__state`, and
  `.discover-skill__state-dot` in `app.css`.
- Data shapes: `activeSkill: string`, `skillState: "pending" | "generated" | "edited" |
  "missing"` from `discover.skillState(activeSkill)`.
- States: `pending` muted, `generated` success, `edited` warning, `missing` error. The header row
  renders the same shape in all four; only the word and the tone change.
- Edge cases: long skill name, narrow pane with an over-wide sidebar, restored mode/tab.
- Accessibility: the `<h2>` carries the path and its `title`; the dot is `aria-hidden`; the state
  text is visible, so color is never the only signal.
- Tokens: existing only; no DTCG change.
- Storybook story to add/update: none; the panel-header story already covers the chrome.
- OpenUI entry to add/update: none.

### Read-only body

- Decision: reuse the pane body and render the skill text in one `<pre>`; render the pending
  notice in its place while `pending`.
- Why: the panel reports a generated policy and takes no input, so a text control would promise a
  mutation the product does not perform.
- Real API: `.discover-skill__body`, `.discover-skill__text`, `.discover-skill__pending`.
- Data shapes: `skillText: string` from `discover.skillText(activeSkill)`, which returns the live
  bytes, the generated baseline while `live` is null, and the empty string with no entry.
- States: `pending` shows the notice; every other state shows the text.
- Edge cases: a missing live file still shows the baseline; long files scroll inside the pane;
  the empty string renders an empty `<pre>` only for a published entry with no bytes.
- Accessibility: the `<pre>` carries `aria-label="<skill> skill text"`; the notice is a plain
  paragraph, so a screen reader reaches it without a landmark.
- Tokens: existing `background` and `mono`; no DTCG change.
- Storybook story to add/update: none.
- OpenUI entry to add/update: none.
