//! Search and find in a message — **phase 2** (docs/MAIL-LIBEWE.md, "Phase
//! 2: the split"). The list's search field (the `query` of `conversations`,
//! lit words in the rows) is phase 1's (view/list.rs); what phase 2 adds is
//! the body's side: selecting and copying text in an HTML body, and finding
//! words in it. Both need the Blitz document kept alive on the painter's
//! thread (an actor answering hit, drag, copy and find), not dropped after
//! the tiles are painted (docs/SPIKE-HTML.md, "Selection").
