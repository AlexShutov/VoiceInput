// VoiceInput puck firmware entry (ESP-IDF, C++17). Hardware build is manual (boards not attached).
// Implemented shared contracts live in components/ui_common (host-tested).
#include "ui_common/theme.hpp"
#include "ui_common/teleprompter_model.hpp"
#include "ui_common/device_state.hpp"
extern "C" void app_main(void) {
    // Board bring-up: LCD 1.85B and AMOLED 1.75C profiles, ES7210/I2S stereo 16 kHz,
    // Wi-Fi WS client (/ws/puck) with device_id=puck-<8hex MAC>, LVGL round UI.
}
