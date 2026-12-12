"""Makes the tests' stand-in for Demucs (engine/crates/ripple-plugin-stems/tests/fixtures/
tiny-demucs.onnx): an ONNX model with htdemucs-v1.onnx's inputs and outputs (mix [1, 2, L],
spec [1, 4, 2048, T] -> freq [1, 4, 4, 2048, T], time [1, 4, 2, L]) in which source s is
FREQ[s] times the spectrogram plus TIME[s] times the mix, so each stem comes out as
(FREQ[s] + TIME[s]) times the recording. A few hundred bytes, so the tests run ONNX Runtime
without the 174 MB model.

    python make_tiny_demucs.py --out tiny-demucs.onnx
"""

import argparse

import numpy as np
import onnx
from onnx import TensorProto, helper, numpy_helper

FREQ = [0.1, 0.2, 0.3, 0.4]
TIME = [0.1, -0.1, 0.05, -0.05]


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--out", required=True)
    a = p.parse_args()
    mix = helper.make_tensor_value_info("mix", TensorProto.FLOAT, [1, 2, "L"])
    spec = helper.make_tensor_value_info("spec", TensorProto.FLOAT, [1, 4, 2048, "T"])
    freq = helper.make_tensor_value_info("freq", TensorProto.FLOAT, [1, 4, 4, 2048, "T"])
    time = helper.make_tensor_value_info("time", TensorProto.FLOAT, [1, 4, 2, "L"])
    inits = [
        numpy_helper.from_array(np.array(FREQ, np.float32).reshape(1, 4, 1, 1, 1), "fg"),
        numpy_helper.from_array(np.array(TIME, np.float32).reshape(1, 4, 1, 1), "tg"),
        numpy_helper.from_array(np.array([1], np.int64), "axis"),
    ]
    nodes = [
        helper.make_node("Unsqueeze", ["spec", "axis"], ["spec1"]),
        helper.make_node("Mul", ["spec1", "fg"], ["freq"]),
        helper.make_node("Unsqueeze", ["mix", "axis"], ["mix1"]),
        helper.make_node("Mul", ["mix1", "tg"], ["time"]),
    ]
    g = helper.make_graph(nodes, "tiny-demucs", [mix, spec], [freq, time], inits)
    m = helper.make_model(g, opset_imports=[helper.make_opsetid("", 17)], producer_name="ripple")
    m.ir_version = 8
    onnx.checker.check_model(m)
    onnx.save(m, a.out)
    print(a.out)


if __name__ == "__main__":
    main()
