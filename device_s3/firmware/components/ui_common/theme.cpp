#include "ui_common/theme.hpp"
#include <algorithm>
#include <cmath>

namespace vi::ui {

static double linear(uint8_t v) {
    double s = v / 255.0;
    return s <= 0.03928 ? s / 12.92 : std::pow((s + 0.055) / 1.055, 2.4);
}

static double rel_lum(Color c) {
    return 0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b);
}

double ThemeProfile::contrast_ratio(Color a, Color b) {
    double la = rel_lum(a), lb = rel_lum(b);
    double hi = std::max(la, lb), lo = std::min(la, lb);
    return (hi + 0.05) / (lo + 0.05);
}

bool ThemeProfile::validate_wcag(std::string* why) const {
    auto fail = [&](const char* name) {
        if (why) *why = name;
        return false;
    };
    if (!wcag_aa(contrast_ratio(accent_fill, background))) return fail("accent_fill vs background");
    if (!wcag_aa(contrast_ratio(current_text, background))) return fail("current_text vs background");
    if (!wcag_aa(contrast_ratio(unread_text, background))) return fail("unread_text vs background");
    if (!wcag_aa(contrast_ratio(on_accent_text, accent_fill))) return fail("on_accent vs accent");
    if (!wcag_aa(contrast_ratio(offline_text, background))) return fail("offline_text vs background");
    if (!wcag_aa(contrast_ratio(arc_track, background))) return fail("arc_track vs background");
    if (!underline_current_word) return fail("current word must be underlined");
    return true;
}

} // namespace vi::ui
