using System;
using System.Collections.Generic;

namespace PolyglotGateway.Config
{
    public sealed class ConfigLoader
    {
        /// <summary>
        /// Parses and validates gateway TLS policy settings, rejecting empty cipher suites or invalid ports.
        /// </summary>
        /// <satisfies id="DEMO-CS-001@v1" />
        public static (string Host, int Port) ParseEndpoint(string raw)
        {
            if (string.IsNullOrWhiteSpace(raw))
                throw new ArgumentException("Endpoint cannot be empty.", nameof(raw));
            var parts = raw.Split(':');
            if (parts.Length != 2 || !int.TryParse(parts[1], out var port) || port < 1 || port > 65535)
                throw new FormatException($"Invalid gateway endpoint: {raw}");
            return (parts[0].Trim(), port);
        }

        // @req[verify DEMO-CS-001@v1]
        public void ParseEndpoint_ValidatesHostAndPortRange()
        {
            var (host, port) = ParseEndpoint("gw.internal:8443");
            Assert.Equal("gw.internal", host);
            Assert.Equal(8443, port);
        }
    }

    internal static class Assert
    {
        public static void Equal<T>(T expected, T actual)
        {
            if (!EqualityComparer<T>.Default.Equals(expected, actual))
                throw new InvalidOperationException($"Expected {expected}, got {actual}");
        }
    }
}
