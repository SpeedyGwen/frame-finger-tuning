#include "frame-compat-ui-flow.hpp"
#include <cassert>
using frame_compat_ui::Command;
int main(){
    frame_compat_ui::Flow savedOn;
    assert(savedOn.next("waiting",true)==Command::None);
    assert(savedOn.next("structurally_compatible",true)==Command::Observe);
    assert(savedOn.next("structurally_compatible",true)==Command::None);
    assert(savedOn.next("observing",true)==Command::None);
    assert(savedOn.next("verified",false)==Command::None);
    assert(savedOn.next("verified",true)==Command::Activate);
    assert(savedOn.next("verified",true)==Command::None);
    assert(savedOn.next("active",false)==Command::None);
    assert(savedOn.next("active",true)==Command::None);
    assert(savedOn.next("waiting",true)==Command::None);
    assert(savedOn.next("verified",true)==Command::None);
    assert(savedOn.next("structurally_compatible",true)==Command::Observe);
    assert(savedOn.next("verified",true)==Command::Activate);
    frame_compat_ui::Flow delayed;
    for(auto state:{"structurally_compatible","verified"}){
        auto command=state[0]=='s'?Command::Observe:Command::Activate;
        assert(delayed.next(state,true)==command);
        for(int i=0;i<3;i++)assert(delayed.next(state,true)==Command::None);
        assert(delayed.next(state,true)==command);
    }
    for(int i=0;i<10;i++)assert(delayed.next("rejected",true)==Command::None);
    frame_compat_ui::Flow stale;
    assert(stale.next("verified",true)==Command::None);
    frame_compat_ui::Flow off;
    for(auto state:{"waiting","structurally_compatible","verified","active"})
        assert(off.next(state,false)==Command::None);
    for(auto state:{"","rejected","restore_failed","stopped","known"})
        assert(off.next(state,true)==Command::None);
    assert(off.next("structurally_compatible",true)==Command::Observe);
    off.failed();
    assert(off.next("verified",true)==Command::None);
    assert(off.next("structurally_compatible",true)==Command::None);
}
