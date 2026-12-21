#include "finger-smoothing.hpp"
#include "live-meters.hpp"
#include <cassert>
#include <filesystem>
#include <iostream>
int main(){
    using namespace finger_smoothing;
    assert(percent(left-100)==0&&percent(right+100)==100);
    for(int i=0;i<=100;i++)assert(percent(left+(right-left)*i/100.)==i);
    assert(hit(left,y)&&hit(right,y)&&!hit(left,y-44)&&!hit(right+21,y));
    char tmp[]="/tmp/fft-slider-XXXXXX";
    assert(mkdtemp(tmp));
    std::string path=std::string(tmp)+"/smoothing.txt";
    assert(load(path)==initial&&load(path,initialSpread)==50);
    assert(!hit(left,y,spreadY)&&!hit(right,spreadY)&&hit(right,spreadY,spreadY));
    assert(setenv("XDG_RUNTIME_DIR",tmp,1)==0);
    {
        live_meter::Bus panel,driver;
        assert(driver.smoothing()==0);
        for(int i=0;i<=100;i++){
            panel.setSmoothing(i);
            panel.setSpread(100-i);
            assert(driver.spread()==unsigned(101-i));
            assert(driver.smoothing()==unsigned(i+1));
            assert(save(path,i)&&load(path)==i);
        }
        assert(!save(path,-1)&&!save(path,101)&&load(path)==100);
        for(auto invalid:{"","-1","101","0.5","42 bad"}){
            std::ofstream(path)<<invalid;
            assert(load(path)==initial);
        }
    }
    assert(unlink(path.c_str())==0);
    assert(unlink((std::string(tmp)+"/frame-finger-meters-v5").c_str())==0);
    assert(rmdir(tmp)==0);
    std::cout<<"PASS slider geometry, live values, persistence and default\n";
}
