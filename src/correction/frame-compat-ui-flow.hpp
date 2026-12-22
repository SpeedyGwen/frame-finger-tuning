#pragma once
#include <string_view>
namespace frame_compat_ui {
enum class Command { None, Observe, Activate };
// UI intent only: the native controller independently revalidates everything.
// A saved ON preference is the same intent as clicking ON. OFF never attaches.
class Flow {
    // One poll per second. The driver accepts a request for 1.5 seconds,
    // so a stalled SteamVR frame can miss it. Retry only in the same
    // eligible state, never after a rejected route or a failed write.
    unsigned waitingPolls_=0;
    bool observationSent_=false, activationSent_=false, failed_=false;
public:
    Command next(std::string_view verdict, bool requested) {
        if(verdict=="waiting"){
            observationSent_=false;
            activationSent_=false;
        }
        if(failed_||!requested)return Command::None;
        if(verdict=="structurally_compatible" || (verdict=="verified" && observationSent_)){
            if(++waitingPolls_>=4){
                if(verdict=="structurally_compatible")observationSent_=activationSent_=false;
                else activationSent_=false;
                waitingPolls_=0;
            }
        }else waitingPolls_=0;
        if(verdict=="structurally_compatible"&&!observationSent_){
            waitingPolls_=0;observationSent_=true;return Command::Observe;
        }
        if(verdict=="verified"&&observationSent_&&!activationSent_){
            waitingPolls_=0;activationSent_=true;return Command::Activate;
        }
        return Command::None;
    }
    void failed(){failed_=true;}
};
}
