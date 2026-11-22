#include "limiter.hpp"
#include <cassert>
#include <fstream>
#include <iostream>

// Minimal standalone GoogleTest-compatible runner writing JUnit XML without external deps.
// @req[verify DEMO-CPP-001@v1 test=LimiterSuite.ConsumesAndRejects]
void test_consumes_and_rejects() {
    gateway::TokenBucket bucket(5);
    assert(bucket.try_consume(3));
    assert(bucket.tokens() == 2);
    assert(!bucket.try_consume(4));
    bucket.refill(10);
    assert(bucket.tokens() == 5);
}

int main(int argc, char** argv) {
    test_consumes_and_rejects();
    if (argc > 1) {
        std::ofstream xml(argv[1]);
        xml << "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n"
            << "<testsuite name=\"LimiterSuite\" tests=\"1\" failures=\"0\" skipped=\"0\">\n"
            << "  <testcase classname=\"LimiterSuite\" name=\"ConsumesAndRejects\" time=\"0.001\" />\n"
            << "</testsuite>\n";
    }
    std::cout << "LimiterSuite.ConsumesAndRejects PASSED\n";
    return 0;
}
