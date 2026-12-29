#!/bin/sh
# Gets the one C++ dependency, which reads the settings of C++ modules.
cd "$(dirname "$0")" && [ -d third_party/glaze ] || git clone --depth 1 -b v7.0.2 https://github.com/stephenberry/glaze third_party/glaze
