#pragma once
#include <cstdint>
#ifdef FRAME_CURL
extern "C" bool framecurl_native4();
extern "C" int framecurl_index_input(unsigned);
extern "C" int framecurl_native_value(unsigned,unsigned);
extern "C" void framecurl_window(unsigned,unsigned,float,float);
extern "C" void framecurl_compensation(bool);
extern "C" uint64_t framecurl_observations(unsigned);
extern "C" void framecurl_sample(unsigned long long,float);
#endif
#include "frame-beta-paths.hpp"
#include "frame-dynamic-baselines.hpp"
#include "frame-settings-profile.hpp"
#include "scalar-component-identity.hpp"
#include "scalar-off-forwarding.hpp"
#include "finger-deadzone.hpp"
#include <atomic>
#include <memory>
#include <mutex>
#include <optional>
namespace frame_beta {
struct Binding {frame_scalar::ExistingScalar scalar;frame_scalar::DeviceSnapshot device;uint64_t node=0;};
enum class Authority {VerifiedPcOff,FrameOnly};
inline constexpr int learnAllFingers=8;
inline constexpr uint64_t learningDurationMs=1500;
class FingerBank {
 struct Record {
  Binding binding;
  uint64_t generation=0;
  std::atomic<bool> enabled{true},ambiguous{false};
  std::atomic<uint64_t> receiver{0},metadataUntil{0},successes{0},failures{0};
  std::atomic<int> rawInput{-1};
  std::atomic<uint64_t> lastInputTime{0},lastNonzeroTime{0};
  std::atomic<bool> exactZero{false};
  std::mutex samples;
  frame_correction::FingerDeadzone zone;
  uint64_t settingsRevision=0,lastLearnUntil=0,windowUntil=0,windowRevision=0,windowStart=0;
  std::array<float,63> learningSamples{};
  unsigned sampleCount=0;
  // A stationary capacitive channel emits no events. Check that this same hand
  // is still delivering new skeletal frames before observing its current state.
  uint64_t skeletonCount=0,lastCheck=0;
  std::array<int,8> steady{};unsigned checks=0;
 };
 using Records=std::array<std::shared_ptr<Record>,8>;
 struct Control {
  frame_settings::Profile profile;
  Baselines baselines;
  bool on=false;uint64_t issued=0,until=0,revision=0;
  int learn=-1;uint64_t learnUntil=0;
 };
 std::shared_ptr<const Records> records;
 std::shared_ptr<const Control> control;
 Baselines savedBaselines;
 uint64_t epoch=0,lastConfigure=0,lastRenew=0;
 std::atomic<uint64_t> changedCalls{0};
public:
 struct LearningResult {unsigned row=0,samples=0;bool applied=false;};
private:
 std::array<std::optional<LearningResult>,8> learningResults{}; // control thread only
 static frame_correction::DeadzoneSettings settingsFor(const frame_settings::Profile& profile,unsigned row){
  const auto& finger=profile.fingers[row];
  frame_correction::DeadzoneSettings settings;settings.enabled=finger.selected;settings.manual=finger.threshold;
  settings.mode=finger.dynamic?frame_correction::DeadzoneMode::Dynamic:frame_correction::DeadzoneMode::Manual;
  settings.fullTouch=finger.fullTouch;
#ifdef FRAME_CURL
  // Reserve light contact for spread during automatic calibration. Manual
  // thresholds replace this floor, including an explicit zero.
  if(row%4==0&&finger.dynamic)settings.dynamicFloor=frame_settings::indexDeadzone;
#endif
  return settings;
 }
 static bool valid(const Binding& b,unsigned row){
  auto a=frame_scalar::deviceFromContainer(b.scalar.container),c=frame_scalar::deviceFromComponent(b.scalar.component);
  auto hand=row<4?frame_scalar::Hand::Left:frame_scalar::Hand::Right;
  return a&&c&&*a==*c&&*a==b.device.index&&b.node&&b.device.connected&&b.device.type=="frame_controller"&&
   !b.device.serial.empty()&&b.scalar.serial==b.device.serial&&b.scalar.hand==hand&&b.device.hand==hand&&
   b.scalar.path==fingerPaths[row%4]&&b.scalar.metadataVerified&&b.scalar.normalizedOneSided;
 }
 static bool same(const Binding& a,const Binding& b){return a.node==b.node&&a.scalar.component==b.scalar.component&&
  a.scalar.container==b.scalar.container&&a.device.serial==b.device.serial&&a.device.hand==b.device.hand&&a.scalar.path==b.scalar.path;}
 static void loadZone(Record& record,const Control& current,unsigned row){
  if(record.settingsRevision==current.revision)return;
  record.settingsRevision=current.revision;
  record.zone.reset();
  const auto& saved=current.baselines[row];
  if(saved&&saved->serial==record.binding.device.serial)
   record.zone.setLearnedBaseline(saved->value,settingsFor(current.profile,row));
 }
public:
 void restoreBaselines(Baselines values){savedBaselines=std::move(values);}
 const Baselines& baselines()const{return savedBaselines;}
 void clear(){
  auto old=std::atomic_load(&records);if(old)for(auto& r:*old)if(r)r->enabled.store(false);
  std::atomic_store(&records,std::shared_ptr<const Records>{});off();
 }
 void off(){
#ifdef FRAME_CURL
  framecurl_compensation(false);
#endif
  std::atomic_store(&control,std::shared_ptr<const Control>{});}
 void configure(const std::array<std::optional<Binding>,8>& bindings,uint64_t now){
  if(now<lastConfigure){clear();return;}lastConfigure=now;
  auto old=std::atomic_load(&records);auto next=std::make_shared<Records>();
  for(unsigned i=0;i<8;++i){
   auto previous=old?(*old)[i]:nullptr;
   if(bindings[i]&&valid(*bindings[i],i)&&now&&now<=UINT64_MAX-metadataLifetimeMs){
    if(previous&&same(previous->binding,*bindings[i]))(*next)[i]=previous;
    else if(epoch<UINT64_MAX){auto r=std::make_shared<Record>();r->binding=*bindings[i];r->generation=++epoch;(*next)[i]=r;}
    if((*next)[i])(*next)[i]->metadataUntil.store(now+metadataLifetimeMs);
   }
   if(previous&&previous!=(*next)[i])previous->enabled.store(false);
  }
  std::shared_ptr<const Records> immutable=next;std::atomic_store(&records,std::move(immutable));
 }
 // Control-thread only. All timestamps are from the same Frame monotonic clock.
 bool renew(const frame_settings::Profile& profile,uint64_t revision,bool verifiedRuntime,
            uint64_t uiStamp,uint64_t pcStamp,uint64_t now,int learning=-1,uint64_t learnUntil=0,Authority authority=Authority::VerifiedPcOff,unsigned learnMask=255){
  if(now<lastRenew){off();return false;}lastRenew=now;
  if(!verifiedRuntime||!revision||!now||!uiStamp||uiStamp>now||now-uiStamp>=uiLifetimeMs||
     (authority==Authority::VerifiedPcOff&&(!pcStamp||pcStamp>now||now-pcStamp>=pcLifetimeMs))||now>UINT64_MAX-2000||
     frame_settings::serialize(profile).empty()||learning < -1||learning>learnAllFingers){off();return false;}
  auto next=std::make_shared<Control>();next->profile=profile;next->baselines=savedBaselines;next->on=profile.requested;
  next->issued=now;next->until=authority==Authority::FrameOnly?uiStamp+uiLifetimeMs:std::min(uiStamp+uiLifetimeMs,pcStamp+pcLifetimeMs);next->revision=revision;
  next->learn=learning;next->learnUntil=learnUntil;
  // Finalize on the control thread, even when no event arrives at the deadline.
  // A cached value alone is never enough. A failed request keeps its previous baseline.
  auto set=std::atomic_load(&records);
  auto previous=std::atomic_load(&control);
  if(set&&learning>=0)
   for(unsigned row=0;row<set->size();++row){
   if(learning==learnAllFingers?!(learnMask&(1u<<row)):static_cast<unsigned>(learning)!=row)continue;
   auto r=(*set)[row];
   if(r&&r->enabled.load()&&!r->ambiguous.load()&&r->receiver.load()&&now<r->metadataUntil.load()){
    std::unique_lock<std::mutex> lock(r->samples,std::try_to_lock);
    if(lock.owns_lock()){
     auto settings=settingsFor(profile,row);
     if(r->windowUntil&&(!previous||!previous->on||!next->on||r->windowRevision!=revision||
                          r->windowUntil!=learnUntil||now>=previous->until)){
      r->windowUntil=0;r->sampleCount=0;
     }
     if(next->on&&settings.enabled&&settings.mode==frame_correction::DeadzoneMode::Dynamic&&
        learnUntil>now&&r->lastLearnUntil!=learnUntil&&
        (learning!=learnAllFingers||learnUntil-now<=learningDurationMs)){
      r->lastLearnUntil=learnUntil;r->windowUntil=learnUntil;r->windowRevision=revision;r->sampleCount=0;r->windowStart=now;
      r->checks=0;r->lastCheck=now;
#ifdef FRAME_CURL
      r->skeletonCount=framecurl_observations(r->binding.device.index);
#endif
     }
#ifdef FRAME_CURL
     const bool native4=framecurl_native4();
     const int indexValue=row%4==0&&!native4?framecurl_index_input(r->binding.device.index):-1;
     const auto reading=[&]{return native4?framecurl_native_value(r->binding.device.index,row%4):
        indexValue>=0?indexValue:r->rawInput.load();};
     if(r->windowUntil&&now<r->windowUntil&&now>=r->lastCheck+140){
      const uint64_t frames=framecurl_observations(r->binding.device.index);
      const int value=reading();
      if(!frames||frames<=r->skeletonCount||now>r->lastCheck+500||value<0||value>1000)r->checks=0;
      else if(r->checks<r->steady.size())r->steady[r->checks++]=value;
      r->lastCheck=now;r->skeletonCount=frames;
     }
#endif
     if(r->windowUntil&&now>=r->windowUntil){
      bool applied=false;
      const auto inputAt=r->lastInputTime.load();
      bool sameHandLive=false;
      for(unsigned peer=row/4*4;peer<row/4*4+4;++peer){
       const auto& other=(*set)[peer];
       if(!other||other->binding.device.serial!=r->binding.device.serial||!other->enabled.load()||
          other->ambiguous.load()||now>=other->metadataUntil.load())continue;
       const auto activity=other->lastInputTime.load();
       if(activity>=r->windowStart&&activity<r->windowUntil)sameHandLive=true;
      }
      const bool confirmedZero=r->exactZero.load()&&inputAt!=0&&inputAt<r->windowUntil&&
          r->lastNonzeroTime.load()<r->windowStart&&sameHandLive;
      bool stable=false;float resting=0.f;
#ifdef FRAME_CURL
      if(r->checks>=3&&now-r->lastCheck<=500&&framecurl_observations(r->binding.device.index)>r->skeletonCount){
       // A steady final 3/4 second tolerates settling at the start of the capture.
       std::array<int,3> end{{r->steady[r->checks-3],r->steady[r->checks-2],r->steady[r->checks-1]}};
       std::sort(end.begin(),end.end());
       const int current=reading();
       stable=current>=0&&end.back()-end.front()<=75&&std::abs(end[1]-current)<=80;
       resting=end[1]/1000.f;
      }
      // A trigger-only fallback must not learn zero while touching the bumper.
      const bool combined=native4||indexValue>=0;
      if(combined&&!stable){r->sampleCount=0;}
      if(combined?stable:(stable||confirmedZero||r->sampleCount>=3)){
#else
      if(stable||confirmedZero||r->sampleCount>=3){
#endif
       auto first=r->learningSamples.begin();
       auto median=first+r->sampleCount/2;
       if(!confirmedZero)std::nth_element(first,median,first+r->sampleCount);
       const float baseline=stable?resting:confirmedZero?0.f:*median;
       loadZone(*r,*next,row);
#ifdef FRAME_CURL
       // Keep enough usable travel. While the controller is reporting, reject
       // visibly unstable endings instead of learning an early grip as zero.
       if(baseline<=.60f&&baseline+.22<=settings.fullTouch+1e-6&&
          (r->checks<3||stable||confirmedZero))
#endif
       applied=r->zone.setLearnedBaseline(baseline,settings);
       if(applied)next->baselines[row]=savedBaselines[row]=Baseline{r->binding.device.serial,baseline};
      }
      learningResults[row]=LearningResult{row,stable?r->checks:r->sampleCount,applied};
      r->windowUntil=0;r->sampleCount=0;
     }
    }
   }
  }
#ifdef FRAME_CURL
  // Publish the calibrated range separately from the raw signal. This also
  // updates a stationary finger when a profile or learned baseline changes.
  if(set)for(unsigned row=0;row<8;++row){
   auto r=(*set)[row];if(!r)continue;
   const auto settings=settingsFor(next->profile,row);
   const auto& saved=next->baselines[row];
   frame_correction::FingerDeadzone zone;
   if(saved&&saved->serial==r->binding.device.serial)zone.setLearnedBaseline(saved->value,settings);
   float low=0.f,high=1.f;
   if(next->on&&r->enabled.load()&&!r->ambiguous.load()&&zone.maps(settings)&&zone.valid(settings)){
    const auto d=zone.threshold(settings);
    low=static_cast<float>(d);high=static_cast<float>(frame_correction::fullTouchEndpoint(d,settings.fullTouch));
   }
   framecurl_window(r->binding.device.index,1+row%4,low,settings.enabled?high:0.f);
  }
  framecurl_compensation(next->on);
#endif
  std::shared_ptr<const Control> immutable=next;std::atomic_store(&control,std::move(immutable));return true;
 }
 bool renewStandalone(const frame_settings::Profile& profile,uint64_t revision,bool verifiedRuntime,
                      uint64_t uiStamp,uint64_t now,int learning=-1,uint64_t learnUntil=0,unsigned learnMask=255){
  return renew(profile,revision,verifiedRuntime,uiStamp,0,now,learning,learnUntil,Authority::FrameOnly,learnMask);
 }
 std::optional<LearningResult> takeLearningResult(){
  for(auto& result:learningResults)if(result){
   auto completed=result;
   result.reset();
   return completed;
  }
  return {};
 }
 struct Status {
  unsigned present=0,witnessed=0,learned=0;
  bool on=false;
  uint64_t changed=0;
  std::array<int,8> raw{{-1,-1,-1,-1,-1,-1,-1,-1}};
  std::array<int,8> cutoff{{-1,-1,-1,-1,-1,-1,-1,-1}};
 };
 Status status(uint64_t now){
  Status out;out.changed=changedCalls.load();auto c=std::atomic_load(&control);
  out.on=c&&c->on&&now>=c->issued&&now<c->until;
  auto set=std::atomic_load(&records);if(!set)return out;
  for(unsigned i=0;i<8;++i){auto r=(*set)[i];if(!r||!r->enabled.load()||now>=r->metadataUntil.load())continue;
   out.present|=1u<<i;
   if(r->receiver.load()&&!r->ambiguous.load()){
    out.witnessed|=1u<<i;
    out.raw[i]=r->rawInput.load(std::memory_order_relaxed);
   }
   std::unique_lock<std::mutex> lock(r->samples,std::try_to_lock);
   if(lock.owns_lock()&&c&&r->settingsRevision==c->revision){
    if(r->zone.ready())out.learned|=1u<<i;
    const auto settings=settingsFor(c->profile,i);
    if(out.on&&r->zone.maps(settings))
     out.cutoff[i]=static_cast<int>(std::lround(r->zone.threshold(settings)*1000));
   }
  }return out;
 }
 int32_t forward(frame_scalar::ScalarUpdate original,void* receiver,uint64_t component,float input,double offset,uint64_t now,bool allowCorrection=true){
  auto set=std::atomic_load(&records);auto c=std::atomic_load(&control);
  std::shared_ptr<Record> record;unsigned row=0;
  if(set)for(unsigned i=0;i<8;++i)if((*set)[i]&&(*set)[i]->binding.scalar.component==component){record=(*set)[i];row=i;break;}
  if(!record||!record->enabled.load()||record->ambiguous.load()||!receiver||!std::isfinite(input)||input<0||input>1)
   {
    const auto rc=original(receiver,component,input,offset);
#ifdef FRAME_CURL
    if(rc==0)framecurl_sample(component,input);
#endif
    return rc;
   }
  // Observation records only real successful calls; false cannot map or learn.
  const auto address=reinterpret_cast<uintptr_t>(receiver);
#ifdef FRAME_CURL
  // Preserve the original scalar when the skeleton, not this scalar, is calibrated.
  if(framecurl_native4())allowCorrection=false;
#endif
  const auto witnessed=record->receiver.load();float output=input;
  std::unique_lock<std::mutex> lock(record->samples,std::try_to_lock);
  if(lock.owns_lock()){
   if(c)loadZone(*record,*c,row);
   if(allowCorrection&&c&&c->on&&now>=c->issued&&now<c->until&&now<record->metadataUntil.load()&&witnessed==address){
    auto settings=settingsFor(c->profile,row);
    output=static_cast<float>(record->zone.map(input,settings));
   }
  }
  // A replaced/disconnected record is invalidated before its successor publishes.
  if(!record->enabled.load())output=input;
  if(output!=input)changedCalls.fetch_add(1,std::memory_order_relaxed);
  const auto result=original(receiver,component,output,offset);
#ifdef FRAME_CURL
  if(result==0)framecurl_sample(component,input); // Rust applies the published window exactly once.
#endif
  if(allowCorrection&&result==0&&witnessed==address&&c&&c->on&&(c->learn==static_cast<int>(row)||c->learn==learnAllFingers)&&
     now>=c->issued&&now<c->until&&now<c->learnUntil&&now<record->metadataUntil.load()&&
     record->enabled.load()&&!record->ambiguous.load()){
   auto settings=settingsFor(c->profile,row);
   if(lock.owns_lock()&&settings.enabled&&settings.mode==frame_correction::DeadzoneMode::Dynamic&&
      input<=settings.maximum&&record->windowUntil==c->learnUntil&&record->windowRevision==c->revision&&
      record->sampleCount<record->learningSamples.size())
    record->learningSamples[record->sampleCount++]=input;
  }
  if(result==0&&record->enabled.load()){
   record->successes.fetch_add(1,std::memory_order_relaxed);uint64_t expected=0;
   if(!record->receiver.compare_exchange_strong(expected,address)&&expected!=address)
    record->ambiguous.store(true);
   else{
    record->rawInput.store(static_cast<int>(std::lround(input*1000)),std::memory_order_relaxed);
    if(input!=0.f)record->lastNonzeroTime.store(now);
    record->exactZero.store(input==0.f);
    record->lastInputTime.store(now);
   }
  }else if(result!=0){record->failures.fetch_add(1,std::memory_order_relaxed);record->enabled.store(false);}
  return result;
 }
};
}
