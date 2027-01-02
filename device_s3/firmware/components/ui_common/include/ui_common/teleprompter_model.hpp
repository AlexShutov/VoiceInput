#pragma once
#include <cstdint>
#include <string>
#include <vector>

namespace vi::ui {

enum class TeleprompterPhase { Idle, Reading, AwaitingApproval, Done, Aborted };

struct TeleprompterModel {
    std::vector<std::string> words;
    uint32_t read_words = 0;
    uint32_t current_word = 0;
    uint64_t speech_ms = 0;
    bool can_finish = false;
    TeleprompterPhase phase = TeleprompterPhase::Idle;

    void begin(std::vector<std::string> text_words);
    /// Applies server `enroll.progress` (VL-7/Q-24): Done button is enabled only when
    /// can_finish is true; remaining text stays visible.
    void apply_progress(uint32_t read, uint32_t current, uint64_t speech, bool finish_ok);
    bool done_enabled() const { return phase == TeleprompterPhase::Reading && can_finish; }
    /// Returns true only if Done is actually allowed.
    bool press_done();
    void press_cancel();
    void apply_done(const std::string& status, const std::string& reason);
    void apply_approve_required();
    // Q-24 teleprompter layout: whole current sentence + start of next sentence.
    std::string visible_text(size_t max_words = 10) const;
};

} // namespace vi::ui
