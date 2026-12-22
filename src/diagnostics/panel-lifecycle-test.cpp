#include <vector>
#include "panel-lifecycle.hpp"
#include <cassert>

int main() {
    using namespace panel;
    const Time t{};
    Confirmation c;
    assert(c.click(ask,t) == Choice::Redraw && c.countdown == 5);
    assert(c.click(ask,t) == Choice::Ignore); // queued double click
    assert(c.tick(t+4990ms,true) && c.countdown == 1);
    assert(c.tick(t+5s,true) && !c.until);
    assert(c.click(background,t+5s) == Choice::Ignore);
    assert(!finger(background) && !finger(quit) && !finger(-1) && !finger(32));
    assert(finger(0) && finger(31));
    c.click(ask,t);
    assert(c.click(quit,t+5001ms) == Choice::Ignore);
    c.click(ask,t);
    assert(c.tick(t+1s,false));
    assert(c.click(quit,t+2s) == Choice::Ignore);
    c.click(ask,t);
    assert(c.click(700,t) == Choice::Other && !c.until);
    assert(c.click(background,t) == Choice::Ignore);
    c.click(ask,t);
    assert(c.click(quit,t+1s) == Choice::Exit);
    c.click(ask,t);
    assert(c.click(background,t+4990ms) == Choice::Hide);

    int frames = 0;
    std::vector<int> hits{background,quit};
    c.click(ask,t);
    assert(c.refresh(t+1s,false,hits) && hits.empty());
    c.click(ask,t);
    hits={background,quit};
    assert(c.refresh(t+5s,true,hits) && hits.empty());
    for (int a : {background,quit}) assert(c.click(a,t+5s)==Choice::Ignore);
    for (int a : {-42,ask,background,quit,999}) assert(!finger(a));
    Wake wake;
    wake.hide();
    for (bool dashboard : {false,true,false,true}) {
        c.refresh(t,dashboard,hits);
        assert(!wake.poll(t));
    }
    wake.request(t);
    for (int i=0; i<3; ++i) {
        assert(wake.poll(t+i*400ms));
        ++frames;
        assert(!wake.poll(t+i*400ms+399ms));
    }
    assert(frames==3 && wake.hidden && !wake.poll(t+10s));
    wake.request(t+11s);
    assert(wake.poll(t+11s));
    wake.restored();
    assert(!wake.hidden && !wake.poll(t+12s));
}
