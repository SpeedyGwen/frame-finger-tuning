#pragma once
#include <algorithm>
#include <cmath>

namespace frame_correction {
inline constexpr double minimumTouchDeadzone=.01;
inline double fullTouchEndpoint(double cutoff,double fullTouch){
    return std::min(1.,std::max(fullTouch,cutoff+.05));
}
// The manual editor always leaves a usable interval below the saved maximum.
inline double manualThreshold(double requested,double fullTouch){
    return std::clamp(requested,0.,std::min(.90,fullTouch-.05));
}
inline double mapTouchRange(double input,double cutoff,double fullTouch){
    const double end=fullTouchEndpoint(cutoff,fullTouch);
    return std::clamp((input-cutoff)/(end-cutoff),0.,1.);
}
enum class DeadzoneMode { Manual, Dynamic };
struct DeadzoneSettings {
    bool enabled=false;
    DeadzoneMode mode=DeadzoneMode::Manual;
    double manual=0.2;
    double margin=0.02;
    double maximum=0.95;
    double updatePerSecond=0.02;
    double fullTouch=1.;
    double dynamicFloor=0.;
};
// One instance per side and finger. State is RAM-only and never writes input.
class FingerDeadzone {
    double baseline=0;
    bool acquired=false;
public:
    void reset(){baseline=0;acquired=false;}
    bool ready()const{return acquired;}
    bool maps(const DeadzoneSettings& s)const{
        return s.enabled&&(s.mode==DeadzoneMode::Manual||acquired||s.dynamicFloor>0.||s.fullTouch<1.);
    }
    double threshold(const DeadzoneSettings& s)const{
        if(s.mode==DeadzoneMode::Manual)return s.manual;
        const double low=std::max(minimumTouchDeadzone,s.dynamicFloor);
        if(!acquired||baseline==0.)return low;
        return std::clamp(baseline+s.margin,low,std::max(low,s.maximum));
    }
    static bool valid(const DeadzoneSettings& s){
        return std::isfinite(s.dynamicFloor)&&s.dynamicFloor>=0.&&s.dynamicFloor<=s.maximum&&
            std::isfinite(s.manual)&&std::isfinite(s.margin)&&std::isfinite(s.maximum)&&
            std::isfinite(s.updatePerSecond)&&s.manual>=0&&s.manual<=s.maximum&&
            s.margin>=0&&s.margin<=0.2&&s.maximum>=0&&s.maximum<=0.95&&
            s.updatePerSecond>0&&s.updatePerSecond<=0.2&&std::isfinite(s.fullTouch)&&s.fullTouch>=.25&&s.fullTouch<=1.;
    }
    // extendedConfirmed must come from deliberate user input, never inferred curl.
    // frozen prevents updates. Reconnection/serial change must call reset().
    bool observe(double input,double dt,bool extendedConfirmed,bool frozen,const DeadzoneSettings& s){
        if(!s.enabled||s.mode!=DeadzoneMode::Dynamic||!valid(s)||!extendedConfirmed||frozen||
           !std::isfinite(input)||input<0||input>s.maximum||
           !std::isfinite(dt)||dt<=0||dt>0.25)return false;
        if(!acquired){baseline=input;acquired=true;return true;}
        baseline+=std::clamp(input-baseline,-s.updatePerSecond*dt,s.updatePerSecond*dt);
        return true;
    }
    bool setLearnedBaseline(double value,const DeadzoneSettings& s){
        if(!s.enabled||s.mode!=DeadzoneMode::Dynamic||!valid(s)||
           !std::isfinite(value)||value<0||value>s.maximum)return false;
        baseline=value;acquired=true;return true;
    }
    double map(double input,const DeadzoneSettings& s)const{
        if(!maps(s)||!valid(s)||!std::isfinite(input)||input<0||input>1)return input;
        double d=threshold(s);
        return mapTouchRange(input,d,s.fullTouch);
    }
};
}
