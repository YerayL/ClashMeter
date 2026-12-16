"""Offline tests for the per-connection meter. No running proxy is required."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from meter import CounterEngine, route


TYPES = {
    'Node A': 'AnyTLS',
    'Node B': 'Vless',
    'Local': 'Direct',
    'Choice': 'Selector',
}
SOCKET = ('127.0.0.1', 53271, '127.0.0.1', 7897)
HOST = 'api.example.org'


def conn(cid, up, down, *, process='codex.exe', host=HOST,
         chains=('Node A', 'Choice'), sock=SOCKET):
    src, sport, dst, dport = sock
    return {
        'id': cid, 'upload': up, 'download': down, 'chains': list(chains),
        'start': '2025-01-01T01:10:00.000Z',
        'metadata': {
            'network': 'tcp', 'type': 'HTTP Connect',
            'sourceIP': src, 'sourcePort': str(sport),
            'inboundIP': dst, 'inboundPort': str(dport),
            'destinationIP': '192.0.2.40', 'destinationPort': '443',
            'process': process, 'host': host,
        },
    }


class RoutingTests(unittest.TestCase):
    def test_actual_outbound_not_group(self):
        for chains, expected in (
            (['DIRECT'], '直连'),
            (['DIRECT', 'Choice'], '直连'),
            (['Local', 'Choice'], '直连'),
            (['REJECT'], '其他'),
            ([], '未知'),
            (['Node A', 'Choice'], '代理'),
            (['Node B'], '代理'),
        ):
            with self.subTest(chains=chains):
                self.assertEqual(route(chains, TYPES), expected)


class CounterTests(unittest.TestCase):
    key = ('代理', 'codex.exe', HOST)

    def setUp(self):
        self.meter = CounterEngine()

    def sample(self, up, down, *conns, owners=None):
        payload = {
            'connections': list(conns),
            'uploadTotal': up, 'downloadTotal': down,
        }
        return self.meter.step(payload, TYPES, owners or {})

    def test_first_sample_is_baseline_then_count_only_increments(self):
        live, delta, total = self.sample(1200, 3600, conn('a', 10, 700))
        self.assertEqual(live, {self.key: [10, 700]})
        self.assertEqual((delta, total), ({}, (0, 0)))
        live, delta, total = self.sample(1208, 3616, conn('a', 18, 716))
        self.assertEqual(live, {self.key: [18, 716]})
        self.assertEqual(delta, {self.key: [8, 16]})
        self.assertEqual(total, (8, 16))

    def test_mix_new_and_existing_connections_sharing_a_group(self):
        self.sample(500, 900, conn('a', 90, 70))
        live, delta, total = self.sample(
            530, 990,
            conn('a', 93, 95),
            conn('b', 7, 50),
            conn('c', 20, 15, chains=['DIRECT']),
        )
        direct = ('直连', 'codex.exe', HOST)
        self.assertEqual(live, {self.key: [100, 145], direct: [20, 15]})
        self.assertEqual(delta, {self.key: [10, 75], direct: [20, 15]})
        self.assertEqual(total, (30, 90))

    def test_reconnection_same_app_and_site_new_id(self):
        self.sample(1000, 1000, conn('old', 900, 900))
        # A closed connection and unseen short requests affect only the totals.
        self.assertEqual(self.sample(1100, 1010), ({}, {}, (100, 10)))
        live, delta, total = self.sample(1104, 1022, conn('new', 4, 12))
        self.assertEqual(live, {self.key: [4, 12]})
        self.assertEqual(delta, {self.key: [4, 12]})
        self.assertEqual(total, (4, 12))

    def test_restart_establishes_a_fresh_baseline(self):
        self.sample(2000, 5000, conn('old', 1, 2))
        live, delta, total = self.sample(30, 15, conn('new', 20, 10))
        self.assertEqual(live, {self.key: [20, 10]})
        self.assertEqual((delta, total), ({}, (0, 0)))
        _, delta, total = self.sample(32, 16, conn('new', 22, 11))
        self.assertEqual((delta, total), ({self.key: [2, 1]}, (2, 1)))

    def test_one_total_rolling_back_also_resets_the_baseline(self):
        for up, down in [(99, 105), (108, 99)]:
            with self.subTest(up=up, down=down):
                self.meter = CounterEngine()
                self.sample(100, 100)
                _, delta, total = self.sample(up, down, conn('x', 2, 5))
                self.assertEqual((delta, total), ({}, (0, 0)))

    def test_socket_owner_can_be_remembered_only_for_same_connection(self):
        self.sample(0, 0)
        live, _, _ = self.sample(4, 5, conn('a', 4, 5, process=''),
                                 owners={SOCKET: 'codex.exe'})
        self.assertEqual(live, {self.key: [4, 5]})
        _, delta, _ = self.sample(7, 7, conn('a', 7, 7, process=''))
        self.assertEqual(delta, {self.key: [3, 2]})
        self.sample(7, 7)
        live, _, _ = self.sample(8, 8, conn('b', 1, 1, process=''))
        self.assertEqual(live, {('代理', '未识别', HOST): [1, 1]})

    def test_neither_domain_nor_partial_socket_match_identifies_owner(self):
        other_socket = SOCKET[:3] + (7898,)
        host = 'api.anthropic.com'
        live, _, _ = self.sample(1, 2, conn('a', 1, 2, process='', host=host),
                                 owners={other_socket: 'claude.exe'})
        self.assertEqual(live, {('代理', '未识别', host): [1, 2]})

    def test_aggregates_exclude_path_credentials_and_source_address(self):
        c = conn('x', 12, 18, process='node.exe', host='api.anthropic.com')
        c['metadata'].update({
            'processPath': r'C:\Example\private-user\project\node.exe',
            'inboundUser': 'private-user',
            'specialProxy': 'private-route',
        })
        self.sample(0, 0)
        live, delta, _ = self.sample(12, 18, c)
        expected = {('代理', 'node.exe', 'api.anthropic.com'): [12, 18]}
        self.assertEqual(live, expected)
        self.assertEqual(delta, expected)


if __name__ == '__main__':
    unittest.main()
