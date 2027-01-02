#include "ui_common/device_state.hpp"
// std::remove_if via <algorithm> in header

namespace vi::ui {

bool RevisionFlag::apply(bool value, uint64_t rev) {
    if (rev < revision) return false;
    enabled = value;
    revision = rev;
    return true;
}

bool ArchiveCard::ack(const std::string& id, const std::string& sha, uint64_t size) {
    for (auto& d : deliveries) {
        if (d.id == id && d.sha256 == sha && d.size == size) {
            d.acked = true;
            return true;
        }
    }
    return false;
}

} // namespace vi::ui
