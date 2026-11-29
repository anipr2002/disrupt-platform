// Writes XCDR1 messages with Fast-CDR, the serializer of eProsima's Fast DDS (ROS 2's default
// middleware), for the decoder's tests: optional members behind parameter headers, and
// mutable structs and unions as parameter lists (PL_CDR), which pycdr2 cannot write.
//
// Each type is written as fastddsgen 4 writes the code for it: `begin_serialize_type` with
// the type's own encoding, then `scdr << MemberId(id) << value` for each member, then
// `end_serialize_type`, which ends a parameter list with its sentinel. The types are those
// of `xcdr1.idl` as their writer declared them, which is not always as the reader's
// `xcdr1.idl` does: see the comments on each. `fastcdr.sh` builds and runs this.
//
//     fastcdr <folder>

#include <cstdint>
#include <fstream>
#include <iostream>
#include <string>
#include <vector>

#include <fastcdr/Cdr.h>
#include <fastcdr/FastBuffer.h>
#include <fastcdr/xcdr/optional.hpp>

using eprosima::fastcdr::Cdr;
using eprosima::fastcdr::CdrVersion;
using eprosima::fastcdr::EncodingAlgorithmFlag;
using eprosima::fastcdr::FastBuffer;
using eprosima::fastcdr::MemberId;
using eprosima::fastcdr::optional;

enum class Kind : uint32_t { RED, GREEN, BLUE };

struct Pair {
    uint8_t tag;
    double value;
};

struct Optionals {
    optional<int32_t> present;
    double after_present;
    optional<std::string> absent;
    double after_absent;
    optional<Pair> pair;
    optional<std::vector<int32_t>> numbers;
    optional<double> far;
    int32_t tail;
};

struct Inner {
    int32_t count;
    double x;
};

// The writer's `Settings`: its members in another order than the reader's, one the reader
// does not know (`extra`, id 50), and without `missing` and `level`, which the reader's
// declares.
struct Settings {
    Inner inner;
    std::string name;
    float extra;
    double gain;
    Pair pair;
    std::vector<Pair> pairs;
    Kind kind;
    optional<int32_t> limit;
    optional<std::string> note;
    uint64_t big;
    std::vector<Inner> inners;
};

// A mutable union. The writer's has a case 9 the reader's does not.
struct Choice {
    int32_t d;
    double number;
    std::string text;
    uint32_t nine;
};

struct Holder {
    Inner inner;
    double after;
    Choice choice;
    Choice unknown;
    uint8_t last;
};

namespace eprosima {
namespace fastcdr {

static EncodingAlgorithmFlag final_encoding(const Cdr& scdr)
{
    return scdr.get_cdr_version() == CdrVersion::XCDRv2 ? EncodingAlgorithmFlag::PLAIN_CDR2
                                                         : EncodingAlgorithmFlag::PLAIN_CDR;
}

static EncodingAlgorithmFlag mutable_encoding(const Cdr& scdr)
{
    return scdr.get_cdr_version() == CdrVersion::XCDRv2 ? EncodingAlgorithmFlag::PL_CDR2
                                                         : EncodingAlgorithmFlag::PL_CDR;
}

template<>
void serialize(Cdr& scdr, const Pair& data)
{
    Cdr::state current_state(scdr);
    scdr.begin_serialize_type(current_state, final_encoding(scdr));
    scdr << MemberId(0) << data.tag << MemberId(1) << data.value;
    scdr.end_serialize_type(current_state);
}

template<>
void serialize(Cdr& scdr, const Optionals& data)
{
    Cdr::state current_state(scdr);
    scdr.begin_serialize_type(current_state, final_encoding(scdr));
    scdr << MemberId(0) << data.present << MemberId(1) << data.after_present
         << MemberId(2) << data.absent << MemberId(3) << data.after_absent
         << MemberId(4) << data.pair << MemberId(5) << data.numbers
         // `@id(20000)`: past 0x3f00, so behind PID_EXTENDED.
         << MemberId(20000) << data.far << MemberId(20001) << data.tail;
    scdr.end_serialize_type(current_state);
}

template<>
void serialize(Cdr& scdr, const Inner& data)
{
    Cdr::state current_state(scdr);
    scdr.begin_serialize_type(current_state, mutable_encoding(scdr));
    scdr << MemberId(0) << data.count << MemberId(1) << data.x;
    scdr.end_serialize_type(current_state);
}

template<>
void serialize(Cdr& scdr, const Settings& data)
{
    Cdr::state current_state(scdr);
    scdr.begin_serialize_type(current_state, mutable_encoding(scdr));
    MemberId gain(0);
    // As fastddsgen marks a key member.
    gain.must_understand = true;
    scdr << MemberId(20001) << data.inner << MemberId(1) << data.name << MemberId(50) << data.extra
         << gain << data.gain << MemberId(2) << data.pair << MemberId(3) << data.pairs
         << MemberId(4) << data.kind << MemberId(5) << data.limit << MemberId(6) << data.note
         << MemberId(20000) << data.big << MemberId(20002) << data.inners;
    scdr.end_serialize_type(current_state);
}

template<>
void serialize(Cdr& scdr, const Choice& data)
{
    Cdr::state current_state(scdr);
    scdr.begin_serialize_type(current_state, mutable_encoding(scdr));
    scdr << MemberId(0) << data.d;
    switch (data.d)
    {
        case 1:
            scdr << MemberId(1) << data.number;
            break;
        case 2:
            scdr << MemberId(2) << data.text;
            break;
        case 9:
            scdr << MemberId(3) << data.nine;
            break;
        default:
            break;
    }
    scdr.end_serialize_type(current_state);
}

template<>
void serialize(Cdr& scdr, const Holder& data)
{
    Cdr::state current_state(scdr);
    scdr.begin_serialize_type(current_state, final_encoding(scdr));
    scdr << MemberId(0) << data.inner << MemberId(1) << data.after << MemberId(2) << data.choice
         << MemberId(3) << data.unknown << MemberId(4) << data.last;
    scdr.end_serialize_type(current_state);
}

}  // namespace fastcdr
}  // namespace eprosima

// Writes one message as Fast DDS writes a sample: the encapsulation its top type's
// extensibility calls for, then the value.
template<class T>
static void write(const std::string& folder, const std::string& name, const T& value,
                  EncodingAlgorithmFlag top, Cdr::Endianness endianness)
{
    std::vector<char> memory(4096);
    FastBuffer buffer(memory.data(), memory.size());
    Cdr scdr(buffer, endianness, CdrVersion::XCDRv1);
    scdr.set_encoding_flag(top);
    scdr.serialize_encapsulation();
    scdr << value;
    std::ofstream(folder + "/" + name + ".bin", std::ios::binary)
        .write(memory.data(), static_cast<std::streamsize>(scdr.get_serialized_data_length()));
    std::cout << name << " " << scdr.get_serialized_data_length() << "\n";
}

int main(int argc, char** argv)
{
    if (argc != 2)
    {
        std::cerr << "usage: fastcdr <folder>\n";
        return 2;
    }
    const std::string folder = argv[1];

    Optionals optionals;
    optionals.present = 7;
    optionals.after_present = 1.5;
    optionals.after_absent = -2.0;
    optionals.pair = Pair{9, 0.25};
    optionals.numbers = std::vector<int32_t>{1, -2, 3};
    optionals.far = 6.5;
    optionals.tail = 42;
    write(folder, "optionals_xcdr1", optionals, EncodingAlgorithmFlag::PLAIN_CDR,
          Cdr::LITTLE_ENDIANNESS);

    Settings settings;
    settings.inner = Inner{4, -0.25};
    settings.name = "arm";
    settings.extra = 3.5f;
    settings.gain = 0.5;
    settings.pair = Pair{1, 2.5};
    settings.pairs = {Pair{2, -1.0}, Pair{3, 0.125}};
    settings.kind = Kind::BLUE;
    settings.limit = 100;
    settings.big = UINT64_MAX;
    settings.inners = {Inner{5, 1.0}, Inner{-6, 2.0}};
    write(folder, "settings_xcdr1", settings, EncodingAlgorithmFlag::PL_CDR,
          Cdr::LITTLE_ENDIANNESS);
    write(folder, "settings_xcdr1_be", settings, EncodingAlgorithmFlag::PL_CDR,
          Cdr::BIG_ENDIANNESS);

    Holder holder;
    holder.inner = Inner{2, 1.5};
    holder.after = -3.25;
    holder.choice = Choice{1, 6.5, "", 0};
    holder.unknown = Choice{9, 0.0, "", 77};
    holder.last = 0xab;
    write(folder, "holder_xcdr1", holder, EncodingAlgorithmFlag::PLAIN_CDR,
          Cdr::LITTLE_ENDIANNESS);
    return 0;
}
