#include "ui_common/theme.hpp"
#include "ui_common/teleprompter_model.hpp"
#include "ui_common/device_state.hpp"
#include <cassert>
#include <iostream>

using namespace vi::ui;

int main() {
    // Q-21 palette & WCAG AA.
    ThemeProfile th;
    std::string why;
    assert(th.validate_wcag(&why));
    assert(th.accent_fill == (Color{0x4F, 0x7D, 0xF0}));
    assert(th.current_text == (Color{0xF2, 0xF6, 0xFF}));
    assert(th.unread_text == (Color{0x9E, 0xDC, 0xFF}));
    assert(th.offline_text == (Color{0x8E, 0x9A, 0xAF}));
    assert(th.arc_track == (Color{0x3A, 0x46, 0x58}));
    // Old #1D4ED8 on dark background fails contrast, ensuring regression is visible.
    assert(!ThemeProfile::wcag_aa(ThemeProfile::contrast_ratio(Color{0x1D,0x4E,0xD8}, Color{0x05,0x07,0x0D})));

    // Teleprompter: done only when server confirmed can_finish; cancel/approval paths.
    TeleprompterModel tp;
    tp.begin({"one", "two.", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven"});
    tp.apply_progress(2, 2, 1500, false);
    assert(!tp.done_enabled());
    assert(!tp.press_done());
    assert(tp.phase == TeleprompterPhase::Reading);
    tp.apply_progress(10, 10, 21000, true);
    assert(tp.done_enabled());
    assert(tp.visible_text(10).rfind("three", 0) == 0); // current sentence + next start
    assert(tp.press_done());
    assert(tp.phase == TeleprompterPhase::AwaitingApproval);
    tp.apply_approve_required();
    assert(tp.phase == TeleprompterPhase::AwaitingApproval);
    tp.apply_done("completed", "");
    assert(tp.phase == TeleprompterPhase::Done);
    tp.begin({"a", "b"});
    tp.press_cancel();
    assert(tp.phase == TeleprompterPhase::Aborted);

    // VL-5 revision precedence: stale revision ignored, newer wins.
    RevisionFlag f;
    assert(f.apply(true, 2));
    assert(!f.apply(false, 1));
    assert(f.enabled && f.revision == 2);
    assert(f.apply(false, 3));
    assert(!f.enabled);

    // Pending key store / delete confirmation family.
    PendingKeyStore ks;
    ks.request_store();
    assert(ks.pending_store && !ks.has_key);
    ks.confirm_stored();
    assert(!ks.pending_store && ks.has_key);
    ks.request_delete("vp-1");
    assert(!ks.confirm_deleted("vp-2"));
    assert(ks.confirm_deleted("vp-1") && !ks.has_key);

    // Archive card clear by epoch and acked deliveries only.
    ArchiveCard card;
    card.enabled = true;
    card.deliveries.push_back({"d1", "s1", 10, false});
    card.deliveries.push_back({"d2", "s2", 20, true});
    assert(card.ack("d2", "s2", 20));
    assert(!card.ack("d1", "bad", 10));
    card.clear(2);
    assert(card.epoch == 2);
    assert(card.deliveries.size() == 1 && card.deliveries[0].id == "d1");

    std::cout << "ui_host tests passed\n";
    return 0;
}
