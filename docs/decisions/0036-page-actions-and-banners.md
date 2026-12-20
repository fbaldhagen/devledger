# 0036 — Where a page's actions go, and how banners look

- Status: accepted
- Date: 2026-12-17
- Amends: 0027

## Context

The Journal and Decisions readers and editors (backlog T5, J2, D1) put their
buttons in a row at the *bottom* of the page, where they scrolled out of sight
in long entries, and **Delete was a solid red block** as loud as Save. The
window's message strip showed bare red or dimmed text, so a success, a hint and
a failure were told apart only by a faint colour.

## Decision

1. **An action band across the top** of every reader and editor page
   (`components/action_bar.rs`). It has a quiet caption on the left ("Journal
   entry", "Editing entry", "Decision", "Editing decision") and the buttons on
   the right. It sits outside the scrolling content, so the buttons never move away.
2. **Roles, not hand-picked classes.** Each button has a `Role` (Primary,
   Secondary, Destructive); the pure module `ui/src/action_roles.rs` decides the
   order and the look:
   - the **primary** action is rightmost and the only *filled* button (Save);
   - **secondary** actions sit left of it and stay plain (Edit, Cancel);
   - a **destructive** action is leftmost, **set apart by a rule**, flat, with a
     trash icon, and red only as text (`dl-destructive`); it tints on hover. It is
     never the theme's solid `destructive-action`.
   In the reader, Edit is secondary: reading is the page's purpose and nothing
   there is "the" action to push.
3. **Banners have a kind** (`Error`, `Info`): a tinted strip, a 4 px edge in the
   kind's colour, an icon, and the theme's normal text colour. Colour is not the
   only signal: the icon differs and the strip carries a spoken "Error"/"Notice".
4. **Contrast is tested.** Banner text on its tint (error and five accents of
   every lightness, four themes), the banner icon (3:1), and the Delete text at
   rest and on hover (4.5:1). The Delete test failed at first on the dark
   stand-in (4.40), so it has its own colour (`DESTRUCTIVE_TEXT_MIX` 0.74).

## Not done

- Next actions, Board and Explorer keep their own bars (`DetailReader`); they could
  adopt the band later. No success/warning banner kind yet (saved/deleted notices
  use Info). No auto-dismiss.
- Editors that are dialogs (`present_form`) are unchanged.
- The Explorer's right-pane header band (G2) was not part of this slice.

## Consequences

Any new reader or editor page gets the same anatomy by listing its buttons with a
role. Buttons that were `destructive-action` elsewhere are unchanged.
