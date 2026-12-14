# Remote Relay

Remote Relay lets you watch and drive your Xade Code sessions from a phone or any browser, on your local network (Wi-Fi or Ethernet) or over mobile data (5G/4G). There is no cloud server and no account: the phone talks straight to your computer.

## Pair a phone

1. Connect the phone and the computer to the same local network, such as the same Wi-Fi.
2. In Xade Code, click the phone icon in the top bar (or open the app menu and choose **Remote Relay**), then click **Start sharing**.
3. Scan the QR code with the phone's camera and open the link. The page asks for nothing until you press **Connect to Xade Code**.
4. The phone shows a 4-digit code. Xade Code shows one too.
5. Click **Allow** in Xade Code only if both show the same digits. If the phone shows a different code, or none, click **Reject**.

If the link does not open the connection, copy the answer shown on the phone and paste it into Xade Code's **Or paste the answer** field, then click **Pair**.

The QR code expires after one minute; **New code** makes another. A pasted answer is still accepted for three minutes, enough to copy it over from a phone on mobile data. Pairing admits one phone at a time.

## What the phone can do

- List your open and recent sessions, Multi-Sessions included, and read their transcripts as they stream. A chat opens on its latest messages; scroll up to load earlier ones.
- Start a new chat with the pencil at the top: pick one of your open workspaces, then a ready CLI and a model (or the one you last used with it, with its effort and Auto mode), or one of your saved teams for a Multi-Session.
- Close a chat with the × in its header: it closes on the desktop too, window included, and stays in Recent.
- Send a prompt, steer a running turn, and stop it. In a Multi-Session, type `#` to pick the member to send it to.
- Attach files from the phone (up to 50 MB each) with the paperclip. They are saved in Xade Code's temporary attachments folder and added to the message as `@path`, like an attachment on the desktop.
- Approve or deny a permission request, or approve and turn Auto on. The desktop shows Auto on when the phone did.
- Resume a Multi-Session's paused broadcasts.

The page is updated with each Xade Code release. When the page and your desktop run different versions, the page says which one to update; everything the older side supports keeps working.

The phone never sees your settings, credentials or quota. Typed text and screenshots from Computer Use are not sent: the phone sees the same cleaned records the transcript stores.

## Privacy

- **No server, no account:** Once connected, all chat traffic goes straight between your phone and your computer over an encrypted peer-to-peer link. During pairing only, Xade Code and the phone page each send one tiny ping to `stun.cloudflare.com:3478` so they can find their public addresses (needed when pairing over mobile data). Cloudflare sees both public IP addresses during that ping, but it is never called again once connected and zero session data ever touches any server.
- The page on `xadecode.com/remote` is static. It runs in your phone's browser and only receives what your computer sends it over the peer-to-peer link.
- The link is encrypted, and the 4-digit code ties it to the QR code you scanned. Until you click Allow, Xade Code ignores everything the phone sends and sends it nothing.
- The QR code includes your computer's public address as well as its local one, plus a one-time token. It expires with the code, but do not share a picture of it.
- While sharing is active the computer stays awake. Clicking **Disconnect** on either device or closing Xade Code ends the session and invalidates the reconnect token.

## Away from your network

On the same local network (Wi-Fi or Ethernet) the phone connects with one tap. To pair over mobile data (5G/4G), switch your phone to mobile data before scanning, then copy or share the answer into Xade Code Desktop. Because there is no relay server, direct mobile connections work through most home routers, though some mobile carriers or strict office/hotel networks block them. If you switch networks mid-session, the page automatically retries reconnecting; if your router or mobile carrier blocks direct dial-back, tap **Reconnect over Wi-Fi** or scan again.

### Reconnecting over mobile data

Many home routers only let in traffic from an address your computer has already sent to. While the phone is in the background, Xade Code keeps its connection open and keeps calling it until the phone comes back or you click **Disconnect**; the page resumes that same connection, so it keeps its port. If the browser tab was closed, the phone comes back on a new port and the reconnect may be dropped. Two settings in `settings.json` fix that by opening the Remote Relay's port:

- `"remote": {"port_mapping": true}` (the default) asks your router to open the port automatically through UPnP or NAT-PMP. It works when UPnP is turned on in your router; the port closes again when sharing stops.
- `"remote": {"udp_port": …}` is the UDP port Xade Code uses. The first time a phone connects, the free port it picked is saved here, so it stays the same from then on. Add one port-forward rule on your router for that port (UDP, same port, to your computer) and reconnecting works even with UPnP off. Change the number to use another port; set `0` to pick a new free one at the next connection.

#### Forward the port on your router (once)

Do this if the Remote Relay dialog says **not forwarded by the router** and you want a closed or reopened phone tab to reconnect over mobile data. It is not needed on Wi-Fi, or when the phone only went to the background.

1. Connect your phone once, so the port is saved. Open the Remote Relay dialog and read the **This computer** line, for example `192.168.2.12:65063`: the first part is your computer's local IP, the number after `:` is the port.
2. Give your computer a fixed local IP: in your router's settings, add a DHCP reservation (sometimes called *static lease* or *address reservation*) for this computer. Otherwise the router may hand it a different IP later and the rule stops working.
3. Add a port-forward rule (sometimes under *NAT*, *Virtual server* or *Port forwarding*):
   - Protocol: **UDP**
   - External port: the port from step 1 (e.g. `65063`)
   - Internal IP: the local IP from step 1 (e.g. `192.168.2.12`)
   - Internal port: the same port (e.g. `65063`)
4. Save, then start sharing again. The dialog's public address line shows your public IP and port; a phone on mobile data can now reach it even after its tab was closed.

If your router offers **UPnP**, turning it on does the same without a manual rule. If the computer's firewall asks, allow Xade Code to receive incoming connections. Some mobile carriers or office networks still block direct connections; there, reconnect over Wi-Fi.

## Platform notes

- **macOS** asks once to let Xade Code find devices on your local network. Allow it, or the phone cannot reach the computer.
- A firewall that blocks incoming UDP, or Wi-Fi with client isolation (some guest and office networks), stops the link. Xade Code says it could not reach the phone after two minutes.
- **Mobile backgrounding:** Short app switches keep the connection alive. If iOS or Android suspends or kills the browser tab in the background, reopen `xadecode.com/remote` — the page automatically retries reconnecting (with backoff, pausing while hidden and retrying right away when you return or your network comes back) without scanning a new QR code or clicking Allow again. This works on Wi-Fi and over mobile data unless your home router or mobile carrier blocks direct peer-to-peer dial-back, in which case tap **Reconnect over Wi-Fi**, tap **Stop**, or scan again.
