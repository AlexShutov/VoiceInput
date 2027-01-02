#pragma once
#include <cstdint>
#include <string>

namespace vi::ui {

struct Color {
    uint8_t r = 0, g = 0, b = 0;
    bool operator==(const Color& o) const { return r == o.r && g == o.g && b == o.b; }
};

struct ThemeProfile {
    Color background{0x05, 0x07, 0x0D};
    Color accent_fill{0x4F, 0x7D, 0xF0};      // Q-21 read-word / accent
    Color current_text{0xF2, 0xF6, 0xFF};
    Color unread_text{0x9E, 0xDC, 0xFF};
    Color offline_text{0x8E, 0x9A, 0xAF};
    Color arc_track{0x3A, 0x46, 0x58};
    Color on_accent_text{0x05, 0x07, 0x0D};
    bool underline_current_word = true;

    static ThemeProfile lcd_light() { return ThemeProfile{}; }
    static ThemeProfile amoled_dark() { return ThemeProfile{}; }
    static double contrast_ratio(Color a, Color b);
    static bool wcag_aa(double ratio) { return ratio >= 4.5; }
    bool validate_wcag(std::string* why = nullptr) const;
};

} // namespace vi::ui
