Feature: US-3 — Modern base pipeline
  As the owner, I want my base edits on darktable's current scene-referred approach instead of
  the display-referred stack I kept out of habit.

  Every edit the tool makes corrects the lens ("Objektivkorrektur"). For a lens that reports
  itself, darktable's lens correction uses the correction data the camera stores in the raw, as
  darktable sets it when I switch the module on. A lens that doesn't report itself (my manual
  Samyang 12 mm) gets my lens preset "12mm, f/2.0".

  @darktable-app
  Rule: Every edit corrects the lens

    Scenario: A lens that reports itself
      Given a day photo the tool has edited
      Then its edit corrects the lens as darktable does when I switch the correction on

    Scenario Outline: A lens that doesn't report itself
      Given <photo>
      Then its edit corrects the lens with my preset "12mm, f/2.0"

      Examples:
        | photo                                                   |
        | an aurora photo the tool has edited in a "violet" night |
        | a night photo the tool has edited                       |
