#pragma once
#include <algorithm>
#include <chrono>
#include <optional>

namespace panel {
using Time = std::chrono::steady_clock::time_point;
using namespace std::chrono_literals;
constexpr int ask = 102, background = 107, quit = 108;
constexpr bool finger(int action) { return action >= 0 && action < 32; }

enum class Choice { Ignore, Redraw, Hide, Exit, Other };
struct Confirmation {
    std::optional<Time> until;
    int countdown = 0;
    void cancel() { until.reset(); countdown = 0; }
    bool tick(Time now, bool visible) {
        if (!until) return false;
        if (!visible || now >= *until) { cancel(); return true; }
        const int left = int(std::chrono::ceil<std::chrono::seconds>(*until - now).count());
        if (left == countdown) return false;
        countdown = left;
        return true;
    }
    template<class Hits>
    bool refresh(Time now, bool visible, Hits& hits) {
        const bool changed = tick(now, visible);
        if (!visible || (changed && !until)) hits.clear();
        return changed;
    }
    Choice click(int action, Time now) {
        if (action == ask) {
            if (until) return Choice::Ignore;
            until = now + 5s;
            countdown = 5;
            return Choice::Redraw;
        }
        if (action == background || action == quit) {
            const bool active = until && now < *until;
            cancel();
            if (!active) return Choice::Ignore;
            return action == background ? Choice::Hide : Choice::Exit;
        }
        cancel();
        return Choice::Other;
    }
};

// Only a consumed launcher request arms a hidden panel.
struct Wake {
    bool hidden = false;
    int remaining = 0;
    Time due{};
    void hide() { hidden = true; remaining = 0; }
    void request(Time now) {
        if (hidden && !remaining) { remaining = 3; due = now; }
    }
    bool poll(Time now) {
        if (!hidden || !remaining || now < due) return false;
        --remaining;
        due = now + 400ms;
        return true;
    }
    void restored() { *this = Wake{}; }
};
} // namespace panel
