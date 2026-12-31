# A real Windows Server for the domain tests

`domain-signin` and `domain-managed` run against a Samba domain controller in
every regression. These run the same checks against Windows Server 2025, by
hand: before a release, and after a change to Samba or the domain code.

1. Download the evaluation ISO from Microsoft's Evaluation Center (free for
   testing, under its licence; 180 days) as
   `~/transom-work/winserver/server2025-eval.iso`.
2. Make the server, once (about 15 minutes, unattended; nothing on a network):

   ```
   docker run --rm --device /dev/kvm -v "$PWD":/src:ro -v ~/transom-work:/work transom-test bash /src/tests/ad/windows-server/build.sh
   ```

3. Run the tests:

   ```
   tools/tb test tests/vm/manual/win-domain-signin.ini
   tools/tb test tests/vm/manual/win-domain-managed.ini
   ```

The server is `WINDC`, with AD, DNS and DHCP for `corp.test`, the same people as
the Samba one, and passwords for this alone. Each test runs it from a throwaway
copy. The two machines share a network of their own inside the test's container.

First run: 2026-12-18, Windows Server 2025 Standard Evaluation (10.0.26100):
both passed.
