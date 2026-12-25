# Common in-memory HTTP fixture for browser QA. No file: URL, DNS, public
# endpoint, disk-backed document root or access to files chosen by a request.
if (-not ('NimboQa.HttpFixture' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Concurrent;
using System.Diagnostics;
using System.IO;
using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;

namespace NimboQa {
    public sealed class HttpFixture : IDisposable {
        private sealed class Page {
            public readonly byte[] Body;
            public int Gets;
            public Page(byte[] body) { Body = (byte[])body.Clone(); }
        }
        private readonly ConcurrentDictionary<string,Page> pages =
            new ConcurrentDictionary<string,Page>(StringComparer.Ordinal);
        private readonly ConcurrentDictionary<int,TcpClient> clients =
            new ConcurrentDictionary<int,TcpClient>();
        private readonly ConcurrentQueue<Exception> errors = new ConcurrentQueue<Exception>();
        private readonly SemaphoreSlim slots = new SemaphoreSlim(16,16);
        private readonly TcpListener listener = new TcpListener(IPAddress.Loopback,0);
        private readonly Task worker;
        private volatile bool stopping;
        private int nextClient;
        public int Port { get; private set; }

        public HttpFixture() {
            listener.Start(32);
            Port = ((IPEndPoint)listener.LocalEndpoint).Port;
            worker = Task.Run(AcceptLoop);
        }

        public string Register(string route, byte[] body) {
            if (stopping || route == null || body == null || route.Length > 160 ||
                !Regex.IsMatch(route, @"\A/[a-zA-Z0-9_-]+\.html\z") ||
                body.Length > 2*1024*1024 || pages.Count >= 128)
                throw new ArgumentException("Invalid QA fixture route or body.");
            if (!pages.TryAdd(route, new Page(body)))
                throw new InvalidOperationException("Duplicate QA fixture route.");
            return "http://127.0.0.1:" + Port + route;
        }

        public int Count(string route) {
            Page page;
            if (!pages.TryGetValue(route,out page)) throw new ArgumentException("Unknown QA route.");
            return Volatile.Read(ref page.Gets);
        }

        private void AcceptLoop() {
            while (!stopping) {
                TcpClient client;
                try { client = listener.AcceptTcpClient(); }
                catch (SocketException) when (stopping) { break; }
                catch (ObjectDisposedException) when (stopping) { break; }
                if (!slots.Wait(0)) { client.Dispose(); continue; }
                int id = Interlocked.Increment(ref nextClient);
                clients.TryAdd(id,client);
                _ = Task.Run(() => {
                    try { Handle(client); }
                    catch (IOException) { } // Browser may abandon a speculative connection.
                    catch (SocketException) { }
                    catch (ObjectDisposedException) { }
                    catch (Exception error) { errors.Enqueue(error); }
                    finally {
                        client.Dispose();
                        slots.Release();
                        TcpClient removed;
                        clients.TryRemove(id,out removed);
                    }
                });
            }
        }

        private static string ReadRequestLine(NetworkStream stream) {
            // Bound request header size and lifetime; only read the request
            // line. No request headers, cookies or unknown paths are logged.
            byte[] buffer = new byte[16384];
            int len = 0;
            var clock = Stopwatch.StartNew();
            while (len < buffer.Length && clock.ElapsedMilliseconds < 2500) {
                int previous = len;
                int read = stream.Read(buffer,len,buffer.Length-len);
                if (read <= 0) return "";
                len += read;
                for (int i=Math.Max(0,previous-3); i+3<len; i++) {
                    if (buffer[i]==13 && buffer[i+1]==10 && buffer[i+2]==13 && buffer[i+3]==10) {
                        int end = Array.IndexOf(buffer,(byte)13,0,len);
                        return end > 0 ? Encoding.ASCII.GetString(buffer,0,end) : "";
                    }
                }
            }
            return "";
        }

        private void Handle(TcpClient client) {
            client.ReceiveTimeout = 1500;
            client.SendTimeout = 1500;
            using (NetworkStream stream = client.GetStream()) {
                string[] parts = ReadRequestLine(stream).Split(' ');
                Page page = null;
                bool matched = parts.Length == 3 &&
                    (parts[0] == "GET" || parts[0] == "HEAD") &&
                    (parts[2] == "HTTP/1.1" || parts[2] == "HTTP/1.0") &&
                    pages.TryGetValue(parts[1],out page);
                if (!matched) {
                    byte[] bad = Encoding.ASCII.GetBytes(
                        "HTTP/1.1 404 Not Found\r\nCache-Control: no-store\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    stream.Write(bad,0,bad.Length);
                    return;
                }
                bool get = parts[0] == "GET";
                if (get) Interlocked.Increment(ref page.Gets);
                byte[] header = Encoding.ASCII.GetBytes(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n" +
                    "Cache-Control: no-store\r\nContent-Length: " + page.Body.Length +
                    "\r\nConnection: close\r\n\r\n");
                stream.Write(header,0,header.Length);
                if (get) stream.Write(page.Body,0,page.Body.Length);
            }
        }

        public void Dispose() {
            if (stopping) return;
            stopping = true;
            listener.Stop();
            try {
                if (!worker.Wait(5000)) throw new TimeoutException("QA HTTP listener did not stop.");
            } finally {
                foreach (var client in clients.Values) client.Dispose();
                if (!SpinWait.SpinUntil(() => clients.IsEmpty,5000))
                    throw new TimeoutException("QA HTTP clients did not stop.");
                slots.Dispose();
            }
            Exception error;
            if (errors.TryDequeue(out error))
                throw new InvalidOperationException("QA HTTP fixture failed.",error);
        }
    }
}
'@
}

function New-QaHttpFixture {
    [NimboQa.HttpFixture]::new()
}

function Get-QaFixtureCounts($Fixture, [object[]]$Pages, [switch]$RequireVisited) {
    foreach ($page in $Pages) {
        $count = $Fixture.Count([string]$page.route)
        if ($RequireVisited -and $count -lt 1) { throw "Fixture page $($page.index) was never requested." }
        [pscustomobject]@{index=$page.index; route=$page.route; sha256=$page.sha256; requests=$count}
    }
}
