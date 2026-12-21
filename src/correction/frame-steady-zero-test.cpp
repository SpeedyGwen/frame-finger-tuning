#define FRAME_CURL 1
#include "frame-finger-bank.hpp"
#include <cassert>
#include <cstdio>
using namespace frame_beta;
using namespace frame_scalar;
static uint64_t frames[3]{};
static bool native=false;
static int nativeValue=-1,indexValue=-1;
extern "C" int framecurl_index_input(unsigned){return indexValue;}
extern "C" bool framecurl_native4(){return native;}
extern "C" int framecurl_native_value(unsigned,unsigned){return nativeValue;}
extern "C" uint64_t framecurl_observations(unsigned id){return frames[id];}
extern "C" void framecurl_compensation(bool){}
static float low[3][5]{};
extern "C" void framecurl_window(unsigned id,unsigned finger,float cutoff,float){low[id][finger]=cutoff;}
extern "C" void framecurl_sample(unsigned long long,float){}
static int32_t pass(void*,uint64_t,float,double){return 0;}
int main(){
 FingerBank bank;frame_settings::Profile p;p.requested=true;
 std::array<std::optional<Binding>,8> inputs{};
 int receiver=1;
 for(unsigned i=0;i<8;++i){
  unsigned id=1+i/4;auto hand=id==1?Hand::Left:Hand::Right;std::string name=id==1?"left":"right";
  inputs[i]=Binding{ExistingScalar{(uint64_t(id)<<32)|(i%4+10),0x100000000ull|id,fingerPaths[i%4],name,hand,true,true,0,false},DeviceSnapshot{id,name,"frame_controller",hand,true,0},0x4000+i*0x100};
  p.fingers[i]={true,true,.2};
 }
 bank.configure(inputs,1000);assert(bank.renewStandalone(p,1,true,1000,1000));
 assert(low[1][1]==.20f&&low[2][1]==.20f&&low[1][2]==0.f);
 auto sample=[&](unsigned row,float value,uint64_t now){bank.forward(pass,&receiver,inputs[row]->scalar.component,value,0,now);};
 for(unsigned i=0;i<8;i++)sample(i,i==0?0.f:.12f,1010);
 auto trial=[&](uint64_t start,unsigned mask,unsigned active,bool moving=false){
  for(unsigned i=0;i<=6;i++){
   const auto t=start+250*i;
   if(active&1)frames[1]+=20;
   if(active&2)frames[2]+=20;
   bank.configure(inputs,t);
   assert(bank.renewStandalone(p,1,true,t,t,learnAllFingers,start+1500,mask));
   if(moving&&i<6)sample(7,i%2?.33f:.05f,t+1);
  }
  unsigned ok=0,reported=0;while(auto r=bank.takeLearningResult()){
   if(r->applied)ok|=1u<<r->row;
   reported|=1u<<r->row;
  }
  assert(reported==mask);return ok;
 };
 assert(trial(1100,255,0)==0); // no current frames on either hand
 assert(trial(2800,255,1)==15); // no scalar changes, left still streaming
 assert(bank.baselines()[0]->value==0.&&bank.baselines()[3]);
 sample(0,.38f,4350);sample(7,.93f,4350);
 assert(trial(4500,240,3)==112); // failed fingers only, reject saturation
 assert(bank.baselines()[0]->value==0.&&!bank.baselines()[7]);
 assert(trial(6200,128,3,true)==0); // unstable ending
 sample(7,.12f,7800);assert(trial(7900,128,3)==128);
 assert(trial(9600,0,3)==0); // thumbs-only retry
 for(auto& v:bank.baselines())assert(v);
 native=true;nativeValue=210;
 assert(trial(11300,1,1)==1);
 assert(std::abs(bank.baselines()[0]->value-.21)<.001);
 assert(std::abs(low[1][1]-.23)<.001); // learned floor is higher, never add 20%
 nativeValue=-1;
 assert(trial(13000,1,1)==0);
 assert(std::abs(bank.baselines()[0]->value-.21)<.001);
 native=false;indexValue=120;
 assert(trial(14700,1,1)==1);
 assert(std::abs(bank.baselines()[0]->value-.12)<.001);
 indexValue=920;
 assert(trial(16400,1,1)==0);
 assert(std::abs(bank.baselines()[0]->value-.12)<.001);
 assert(low[1][1]==.20f&&low[2][1]==.20f);
 assert(bank.status(17900).cutoff[0]==200);
 p.fingers[0]={true,false,0.};p.fingers[4]={true,false,.08};
 assert(bank.renewStandalone(p,2,true,17901,17901));
 assert(low[1][1]==0.f&&low[2][1]==.08f);
 frame_settings::resetIndexCurl(p);
 assert(bank.renewStandalone(p,3,true,17902,17902));
 assert(low[1][1]==.20f&&low[2][1]==.20f&&p.fingers[1].dynamic);
 puts("PASS live steady readings, no stale hand, saturation, movement and retry mask");
}
