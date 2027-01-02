#include "ui_common/teleprompter_model.hpp"

namespace vi::ui {

void TeleprompterModel::begin(std::vector<std::string> text_words) {
    words = std::move(text_words);
    read_words = 0;
    current_word = 0;
    speech_ms = 0;
    can_finish = false;
    phase = TeleprompterPhase::Reading;
}

void TeleprompterModel::apply_progress(uint32_t read, uint32_t current, uint64_t speech, bool finish_ok) {
    if (phase != TeleprompterPhase::Reading && phase != TeleprompterPhase::Idle) return;
    if (phase == TeleprompterPhase::Idle && !words.empty()) phase = TeleprompterPhase::Reading;
    read_words = read;
    current_word = current;
    speech_ms = speech;
    can_finish = finish_ok;
}

bool TeleprompterModel::press_done() {
    if (!done_enabled()) return false;
    phase = TeleprompterPhase::AwaitingApproval;
    can_finish = false;
    return true;
}

void TeleprompterModel::press_cancel() {
    if (phase == TeleprompterPhase::Reading || phase == TeleprompterPhase::AwaitingApproval)
        phase = TeleprompterPhase::Aborted;
}

void TeleprompterModel::apply_done(const std::string& status, const std::string& reason) {
    if (status == "completed") phase = TeleprompterPhase::Done;
    else if (status == "aborted" || reason == "cancelled") phase = TeleprompterPhase::Aborted;
    else phase = TeleprompterPhase::Idle;
    can_finish = false;
}

void TeleprompterModel::apply_approve_required() {
    if (phase == TeleprompterPhase::Reading || phase == TeleprompterPhase::AwaitingApproval)
        phase = TeleprompterPhase::AwaitingApproval;
}

std::string TeleprompterModel::visible_text(size_t max_words) const {
    // Whole current sentence plus start of next, bounded by max_words (layout rule).
    size_t start = 0;
    for (uint32_t i = 0; i < current_word && i < words.size(); ++i) {
        const auto& w = words[i];
        if (!w.empty() && (w.back() == '.' || w.back() == '!' || w.back() == '?')) {
            start = i + 1;
        }
    }
    if (start >= words.size()) start = words.size() ? words.size() - 1 : 0;
    std::string out;
    size_t shown = 0;
    for (size_t i = start; i < words.size() && shown < max_words; ++i, ++shown) {
        if (!out.empty()) out.push_back(' ');
        out += words[i];
    }
    return out;
}

} // namespace vi::ui
