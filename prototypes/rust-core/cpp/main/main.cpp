// A C++ program that owns main and links the Rust core as a static library. See README.md for the command.
#include <fstream>
#include <iostream>
#include <iterator>
#include <string>

extern "C" int tmrw_run(const char* json, std::size_t len);

int main(int argc, char** argv)
{
    if (argc != 2)
        return 2;
    std::ifstream file{argv[1]};
    const std::string json{std::istreambuf_iterator<char>{file}, {}};
    std::cout << "main is C++\n"
              << std::flush;
    return tmrw_run(json.data(), json.size());
}
