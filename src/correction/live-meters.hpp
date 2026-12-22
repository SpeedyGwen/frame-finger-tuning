#pragma once
#include <sys/mman.h>
#include <sys/stat.h>
#include <fcntl.h>
#include <unistd.h>
#include <chrono>
#include <array>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <string>
#include <fstream>
#include <sstream>
#include <algorithm>
#include <vector>
namespace live_meter {
using Clock=std::chrono::steady_clock;
inline uint64_t stamp(){return std::chrono::duration_cast<std::chrono::microseconds>(Clock::now().time_since_epoch()).count();}
struct Window{int enabled=1,low=0,high=1000;bool valid()const{return (enabled==0||enabled==1)&&low>=0&&low<=900&&high>=250&&high<=1000&&high>=low+50;}};
using Config=std::array<Window,2>;
inline constexpr std::array<int,3> origin{{-16,-2,25}};
struct Zones{int enabled=1;std::array<int,3> centre=origin;};
using ZoneConfig=std::array<Zones,2>;
inline ZoneConfig zones(const std::string& file){
 std::ifstream f(file);std::string tag;ZoneConfig c{};
 if(!(f>>tag)||(tag!="FRAME_THUMB_SPACE_1"&&tag!="FRAME_THUMB_SPACE_2"))return {};
 for(auto& s:c){
  if(!(f>>s.enabled)||s.enabled<0||s.enabled>1)return {};
  for(int& x:s.centre)if(!(f>>x)||x< -25||x>25)return {};
  if(tag=="FRAME_THUMB_SPACE_1"&&s.centre[1]==-10)s.centre[1]=origin[1];
 }
 if(f>>tag)return {};
 return c;
}
inline bool saveZones(const std::string& file,const ZoneConfig& cfg){
 std::string tmp=file+".tmp-XXXXXX";int fd=mkstemp(tmp.data());if(fd<0)return false;
 std::ostringstream s;s<<"FRAME_THUMB_SPACE_2";
 for(auto w:cfg){s<<' '<<w.enabled;for(int x:w.centre)s<<' '<<x;}
 auto v=s.str()+"\n";bool ok=write(fd,v.data(),v.size())==static_cast<ssize_t>(v.size());
 if(close(fd)!=0)ok=false;
 if(ok&&!std::rename(tmp.c_str(),file.c_str()))return true;
 unlink(tmp.c_str());return false;
}
inline Config read(const std::string& path){
 std::ifstream f(path);std::string tag;Config c{};
 if(!(f>>tag)||tag!="FRAME_THUMB_1")return {};
 for(auto& w:c)if(!(f>>w.enabled>>w.low>>w.high)||!w.valid())return {};
 if(f>>tag)return {};
 return c;
}
inline bool save(const std::string& path,const Config& c){
 if(!c[0].valid()||!c[1].valid())return false;
 auto tmp=path+".tmp-XXXXXX";int fd=mkstemp(tmp.data());if(fd<0)return false;
 std::ostringstream s;s<<"FRAME_THUMB_1";for(auto w:c)s<<" "<<w.enabled<<" "<<w.low<<" "<<w.high;
 auto body=s.str()+"\n";bool ok=write(fd,body.data(),body.size())==static_cast<ssize_t>(body.size());
 if(close(fd)!=0)ok=false;
 if(ok&&!std::rename(tmp.c_str(),path.c_str()))return true;
 unlink(tmp.c_str());return false;
}
inline bool learn(Window& w,std::vector<int> v,bool full){
 if(v.size()<8)return false;
 std::sort(v.begin(),v.end());
 int n=v[v.size()/2];
 if(n<0||n>1000||v[v.size()*4/5]-v[v.size()/5]>150)return false;
 Window fresh=w;fresh.enabled=1;
 if(full)fresh.high=n;else fresh.low=n==0?10:n+20;
 if(!fresh.valid())return false;
 w=fresh;return true;
}
// Shared local data page. The writer never waits for a dashboard reader.
struct Page{uint64_t seq,at,visibleUntil,painted,lastAge,draws;int values[74];uint32_t smoothingPlusOne, spreadPlusOne, spreadDeadzonePlusOne, spreadModePlusOne;};
using Samples=std::array<int,74>;
class Bus{
 Page* p=nullptr;
public:
 Bus(){
  const auto* runtime=std::getenv("XDG_RUNTIME_DIR");
  std::string path=runtime&&*runtime?runtime:("/run/user/"+std::to_string(getuid()));
  path+="/frame-finger-meters-v5";
  int fd=open(path.c_str(),O_CREAT|O_RDWR|O_CLOEXEC|O_NOFOLLOW,0600);
  if(fd<0)return;
  struct stat st{};
  if(fstat(fd,&st)==0&&S_ISREG(st.st_mode)&&st.st_uid==getuid()&&!(st.st_mode&0077)&&
     st.st_nlink==1&&(st.st_size==4096||(!st.st_size&&ftruncate(fd,4096)==0))){
   auto* m=mmap(nullptr,4096,PROT_READ|PROT_WRITE,MAP_SHARED,fd,0);
   if(m!=MAP_FAILED)p=static_cast<Page*>(m);
  }
  close(fd);
 }
 ~Bus(){if(p)munmap(p,4096);}
 Bus(const Bus&)=delete;
 // Zero means no panel has published a value. The driver also reads the saved
 // setting at startup, so a hidden dashboard does not need to stay visible.
 void setSmoothing(unsigned percent){
  if(p&&percent<=100)__atomic_store_n(&p->smoothingPlusOne,percent+1,__ATOMIC_RELEASE);
 }
 unsigned smoothing()const{return p?__atomic_load_n(&p->smoothingPlusOne,__ATOMIC_ACQUIRE):0;}
 void setSpread(unsigned percent){
  if(p&&percent<=100)__atomic_store_n(&p->spreadPlusOne,percent+1,__ATOMIC_RELEASE);
 }
 unsigned spread()const{return p?__atomic_load_n(&p->spreadPlusOne,__ATOMIC_ACQUIRE):0;}
 void setSpreadMode(unsigned mode){
  if(p&&mode<=2)__atomic_store_n(&p->spreadModePlusOne,mode+1,__ATOMIC_RELEASE);
 }
 unsigned spreadMode()const{return p?__atomic_load_n(&p->spreadModePlusOne,__ATOMIC_ACQUIRE):0;}
 void setSpreadDeadzone(bool on){
  if(p)__atomic_store_n(&p->spreadDeadzonePlusOne,on?2u:1u,__ATOMIC_RELEASE);
 }
 unsigned spreadDeadzone()const{return p?__atomic_load_n(&p->spreadDeadzonePlusOne,__ATOMIC_ACQUIRE):0;}
 void visible(bool on){if(p)__atomic_store_n(&p->visibleUntil,on?stamp()+400000:0,__ATOMIC_RELEASE);}
 bool requested(uint64_t t){return p&&__atomic_load_n(&p->visibleUntil,__ATOMIC_ACQUIRE)>t;}
 void publish(const Samples& a,uint64_t t){
  if(!p)return;
  uint64_t v=__atomic_load_n(&p->seq,__ATOMIC_RELAXED)&~1ULL;
  __atomic_store_n(&p->seq,v+1,__ATOMIC_SEQ_CST);__atomic_thread_fence(__ATOMIC_SEQ_CST);
  __atomic_store_n(&p->at,t,__ATOMIC_RELAXED);
  for(unsigned i=0;i<a.size();++i)__atomic_store_n(&p->values[i],a[i],__ATOMIC_RELAXED);
  __atomic_store_n(&p->seq,v+2,__ATOMIC_RELEASE);
 }
 bool get(Samples& dest,uint64_t& when){
  if(!p)return false;
  auto v=__atomic_load_n(&p->seq,__ATOMIC_ACQUIRE);if(!v||(v&1))return false;
  auto t=__atomic_load_n(&p->at,__ATOMIC_RELAXED);Samples tmp{};
  for(unsigned i=0;i<tmp.size();++i)tmp[i]=__atomic_load_n(&p->values[i],__ATOMIC_RELAXED);
  __atomic_thread_fence(__ATOMIC_ACQUIRE);
  if(__atomic_load_n(&p->seq,__ATOMIC_ACQUIRE)!=v||stamp()-t>180000)return false;
  for(int x:tmp)if(x< -1||x>1000)return false;
  when=t;dest=tmp;return true;
 }
 void painted(uint64_t t){
  if(!p||!t)return;
  auto now=stamp();
  __atomic_store_n(&p->painted,now,__ATOMIC_RELAXED);
  __atomic_store_n(&p->lastAge,now-t,__ATOMIC_RELAXED);
  __atomic_add_fetch(&p->draws,1,__ATOMIC_RELAXED);
 }
};
}
