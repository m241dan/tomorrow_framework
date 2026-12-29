#include "handlers.hpp"
#include "messages_wire.hpp"
#include "tmrw/module.hpp"

using tmrw::HandlerModule, tmrw::InputEvents, tmrw::OutputPorts, tmrw::Port;

using Gain = HandlerModule<gain::GainHandler, InputEvents<gain::Sample>, OutputPorts<Port<1, &gain::Scaled::value>>>;
TMRW_REGISTER_MODULE(Gain, "cpp.gain");
using FallModule = HandlerModule<fall::Fall, InputEvents<fall::Tick>, OutputPorts<Port<1, &fall::Out::height>>>;
TMRW_REGISTER_MODULE(FallModule, "cpp.fall");

using SamplePorts = OutputPorts<Port<1, &SampleOut::sample>>;
using StopPorts = OutputPorts<Port<1, &StopOut::finished>>;
using RelayModule = HandlerModule<Relay, InputEvents<SampleIn>, SamplePorts>;
TMRW_REGISTER_MODULE(RelayModule, "cpp.relay");
using FlakyModule = HandlerModule<Flaky, InputEvents<SampleIn>, SamplePorts>;
TMRW_REGISTER_MODULE(FlakyModule, "cpp.flaky");
using SinkModule = HandlerModule<Sink, InputEvents<SampleIn>, StopPorts>;
TMRW_REGISTER_MODULE(SinkModule, "cpp.sink");
using ReadingSinkModule = HandlerModule<ReadingSink, InputEvents<ReadingIn>, StopPorts>;
TMRW_REGISTER_MODULE(ReadingSinkModule, "cpp.reading_sink");
using ReadingViewSinkModule = HandlerModule<ReadingViewSink, InputEvents<ReadingViewIn>, StopPorts>;
TMRW_REGISTER_MODULE(ReadingViewSinkModule, "cpp.reading_view_sink");
using ToLocalModule = HandlerModule<ToLocal, InputEvents<SampleIn>, OutputPorts<Port<1, &LocalOut::local>>>;
TMRW_REGISTER_MODULE(ToLocalModule, "cpp.to_local");
using FromLocalModule = HandlerModule<FromLocal, InputEvents<LocalIn>, SamplePorts>;
TMRW_REGISTER_MODULE(FromLocalModule, "cpp.from_local");
