# Eternal Mods Command

`/mods` for the Fabric servers Eternal Client runs for singleplayer worlds:
Paper's `/plugins` for Fabric. See `docs/eternal/singleplayer.md`.

Rebuild after changing the source (needs a JDK 25 and a Fabric 26.x server
folder that has started once):

```bash
server-mods/eternal-mods-command/build.sh /path/to/jdk-25/bin /path/to/fabric-server
```

It writes `eternal-localserver/assets/eternal-mods-command.jar`, which the
client embeds; commit both.
