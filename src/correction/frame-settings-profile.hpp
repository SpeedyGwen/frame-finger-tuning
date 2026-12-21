#pragma once
#include <array>
#include <cmath>
#include <cstdint>
#include <iomanip>
#include <sstream>
#include <string>
namespace frame_settings {
struct Finger {bool selected=false,dynamic=false;double threshold=.2,fullTouch=1.;};
struct Profile {bool requested=false;std::array<Finger,8> fingers{};uint64_t baselineReset=0;};
inline constexpr double indexDeadzone=.20;
inline void resetIndexCurl(Profile& profile){
    for(unsigned row:{0u,4u}){
        auto& f=profile.fingers[row];
        f.selected=true;f.dynamic=false;f.threshold=indexDeadzone;
    }
}
inline bool hasFullTouch(unsigned row){return row<8;}
inline bool parse(const std::string& text,Profile& result){
    if(text.size()>4096)return false;
    std::istringstream input(text);std::string tag,extra;int requested=-1;
    Profile next;
    if(!(input>>tag>>requested)||(tag!="FRAME_FINGER_PROFILE_1"&&tag!="FRAME_FINGER_PROFILE_2"&&tag!="FRAME_FINGER_PROFILE_3"&&tag!="FRAME_FINGER_PROFILE_4")||
       (requested!=0&&requested!=1))return false;
    const bool extended=tag!="FRAME_FINGER_PROFILE_1";
    if(tag=="FRAME_FINGER_PROFILE_3"&&(!(input>>next.baselineReset)||!next.baselineReset))return false;
    const bool all=tag=="FRAME_FINGER_PROFILE_4";
    if(all&&!(input>>next.baselineReset))return false;
    next.requested=requested==1;
    for(unsigned row=0;row<8;++row){
        int side=-1,finger=-1,selected=-1;std::string mode;double threshold=0;
        if(!(input>>side>>finger>>selected>>mode>>threshold)||side!=int(row/4)||finger!=int(row%4)||
           (selected!=0&&selected!=1)||(mode!="manual"&&mode!="dynamic")||
           !std::isfinite(threshold)||threshold<0||threshold>.9)return false;
        next.fingers[row]={selected==1,mode=="dynamic",threshold};
        if(extended&&(all||row%4>=2)){
            auto& full=next.fingers[row].fullTouch;
            if(!(input>>full)||!std::isfinite(full)||full<.25||full>1.)return false;
        }
    }
    if(input>>extra)return false;
    result=next;return true;
}
inline std::string serialize(const Profile& profile){
    bool extended=profile.baselineReset!=0,all=false;
    for(unsigned row=0;row<8;++row){
        const double full=profile.fingers[row].fullTouch;
        if(!std::isfinite(full)||full<.25||full>1.||(!hasFullTouch(row)&&full!=1.))return {};
        extended|=full!=1.;all|=row%4<2&&full!=1.;
    }
    std::ostringstream output;
    output<<(all?"FRAME_FINGER_PROFILE_4 ":profile.baselineReset?"FRAME_FINGER_PROFILE_3 ":extended?"FRAME_FINGER_PROFILE_2 ":"FRAME_FINGER_PROFILE_1 ")
        <<profile.requested;
    if(all||profile.baselineReset)output<<' '<<profile.baselineReset;
    output<<'\n'<<std::setprecision(17);
    for(unsigned row=0;row<8;++row){
        const auto& entry=profile.fingers[row];
        if(!std::isfinite(entry.threshold)||entry.threshold<0||entry.threshold>.9)return {};
        output<<row/4<<' '<<row%4<<' '<<entry.selected<<' '<<(entry.dynamic?"dynamic":"manual")<<' '<<entry.threshold;
        if(extended&&(all||row%4>=2))output<<' '<<entry.fullTouch;
        output<<'\n';
    }
    return output.str();
}
}
