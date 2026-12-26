<?php
// floon's protocol without a module: one JSON message a line, read from
// standard input and written to standard output.

function send(int $id, string $method, array $params): void
{
    fwrite(STDOUT, json_encode(['jsonrpc' => '2.0', 'id' => $id, 'method' => $method, 'params' => $params]) . "\n");
}

send(1, 'initialize', ['protocol' => 3, 'client' => ['name' => 'notifier-php', 'version' => '1.0.0']]);
send(2, 'events.subscribe', ['events' => ['agent.attention']]);

while (($line = fgets(STDIN)) !== false) {
    $message = json_decode($line, true);
    if (($message['method'] ?? '') !== 'agent.attention') {
        continue;
    }
    $context = stream_context_create(['http' => [
        'method' => 'POST',
        'content' => 'php: ' . $message['params']['attention'],
        // PHP does not look for a proxy by itself.
        'proxy' => str_replace('http://', 'tcp://', getenv('HTTP_PROXY')),
        'request_fulluri' => true,
    ]]);
    $sent = file_get_contents('http://localhost:18080/floon', false, $context);
    fwrite(STDERR, $sent === false ? "Not sent\n" : "Sent\n");
}
