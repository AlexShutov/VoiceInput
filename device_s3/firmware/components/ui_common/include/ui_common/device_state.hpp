#pragma once
#include <cstdint>
#include <optional>
#include <string>
#include <vector>
#include <algorithm>

namespace vi::ui {

// VL-5/Q-10: newer revision wins; hub owns state, puck caches overrides offline.
struct RevisionFlag {
    bool enabled = false;
    uint64_t revision = 0;
    bool apply(bool value, uint64_t rev);
};

struct LockCache {
    RevisionFlag lock;
    RevisionFlag archive;
    bool biometric_disabled = false;
    // PUCK-32: separate lock and voice states.
    std::string lock_state = "unknown";
    std::string voice_state = "idle";
};

// PUCK-31 pending delete/listen; VL-6/PUCK-33 pending_store until key persist confirmed.
struct PendingKeyStore {
    std::optional<std::string> pending_clear_id;
    bool pending_store = false;
    bool has_key = false;
    void request_store() { pending_store = true; }
    void confirm_stored() { pending_store = false; has_key = true; }
    void request_delete(const std::string& id) { pending_clear_id = id; }
    bool confirm_deleted(const std::string& id) {
        if (pending_clear_id && *pending_clear_id == id) {
            pending_clear_id.reset();
            has_key = false;
            pending_store = false;
            return true;
        }
        return false;
    }
};

// Q-20/VL-74: clear archive by epoch/delivery list, never by puck clock.
struct ArchiveCard {
    uint64_t epoch = 1;
    bool enabled = false;
    bool supported = true;
    struct Delivery { std::string id; std::string sha256; uint64_t size = 0; bool acked = false; };
    std::vector<Delivery> deliveries;
    void clear(uint64_t new_epoch) {
        epoch = new_epoch;
        deliveries.erase(
            std::remove_if(deliveries.begin(), deliveries.end(),
                           [&](const Delivery& d) { return d.acked; }),
            deliveries.end());
    }
    bool ack(const std::string& id, const std::string& sha, uint64_t size);
};

} // namespace vi::ui
