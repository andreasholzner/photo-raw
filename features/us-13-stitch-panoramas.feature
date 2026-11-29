Feature: US-13 — Stitch panoramas
  As the owner, I want confirmed sets stitched and back in my folder without manual steps.

  "confirm and stitch" (or "mark and stitch" for a set I select by hand) stitches the set right
  away: darktable exports its photos, all with the same edit, and hugin's automatic chain stitches
  them (the assistant aligns and crops, the stitcher blends). The panorama "<first> - <last>.tif"
  lands in the set's folder and in its film roll; the photos it was stitched from are tagged
  "photoflow|stitched into|<first> - <last>", and deleting them stays mine (ADR-0003). The
  rendered photos are deleted once darktable has the panorama.

  @darktable-app
  Rule: A confirmed set becomes a panorama in its folder

    Scenario: A set that aligns
      Given a proposed set of two overlapping photos
      When I choose it and press "confirm and stitch"
      Then the folder has the panorama "_DSC8266 - _DSC8267.tif", in darktable with the tags "photoflow|class|panorama" and "photoflow|panorama look|day"
      And both photos carry the tag "photoflow|stitched into|_DSC8266 - _DSC8267"
      And no rendered parts are left

    Scenario: A set that doesn't align
      Given a proposed set of two photos that don't overlap
      When I choose it and press "confirm and stitch"
      Then the open step "panorama: alignment failed" lists both photos
      And the folder has no panorama
      And no rendered parts are left

  @darktable-app
  Rule: A panorama has the day look or my panorama style; the other look is another panorama
    The day look is the tool's day edit (US-9), solved once for the whole set; my style is
    "PanoramaV2 (Tageslicht)" on darktable's defaults, as darktable applies it to a photo nobody
    has edited. The other look is stitched from the set's photos as
    "<first> - <last> (my style).tif" or "… (day look).tif", next to the first panorama, which
    stays as it is. Each look is stitched once: a look the set has already can't be pressed.

    Scenario: My style next to the day look
      Given a panorama the tool has stitched in the day look
      When I select it and press "my style"
      Then the folder has the panorama "_DSC8266 - _DSC8267 (my style).tif", in darktable with the tags "photoflow|class|panorama" and "photoflow|panorama look|my style"
      And the first panorama is unchanged
      When I select the first panorama
      Then the panel shows "selected: panorama · day look"
      And only the buttons "process again, Export for print" can be pressed
