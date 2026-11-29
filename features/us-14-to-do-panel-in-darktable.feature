Feature: US-14 — To-do panel in darktable
  As the owner, I see in darktable what is still open for the current folder and act on it there.

  The panel "photoflow" sits in the lighttable. It lists the open steps of the folder I'm looking
  at — the folder of the photos in the current collection — each with the number of its photos.
  An open step is a tag "photoflow|open|<step>" on the photos (ADR-0002), so the panel lists every
  step the tool records, also the steps of later stories. A photo counts as processed once the
  tool has given it a class, an open step or a report. Its actions are buttons; they act on the
  selected photos and do what I could also do by hand with tags.

  @darktable-app
  Rule: The panel lists the folder's open steps

    Scenario: Open steps with their number of photos
      Given a folder of three photos
      And the open step "check exposure" lists two of them and "day or night?" the third
      When I look at the to-do panel
      Then it lists "check exposure" with 2 photos and "day or night?" with 1 photo

    Scenario: A folder without open steps shows as done
      Given a folder of three photos
      And the tool has processed all three
      When I look at the to-do panel
      Then it shows the folder as done

    Scenario: A folder the tool has never processed shows as not processed
      Given a folder of three photos
      When I look at the to-do panel
      Then it shows the folder as not processed yet

    Scenario: Photos the tool hasn't processed are counted
      Given a folder of three photos
      And the tool has processed two of them
      When I look at the to-do panel
      Then it shows the folder as done, with 1 photo not processed

    Scenario: Choosing a step shows its photos
      Given a folder of three photos
      And the open step "check exposure" lists two of them and "day or night?" the third
      When I choose "check exposure" in the to-do panel
      Then darktable shows only those two photos of the folder, selected
      And the to-do panel still lists both steps

  @darktable-app
  Rule: Steps that only ask me to look are finished with "done"

    Scenario: Marking a photo done
      Given a folder of three photos
      And the open step "check exposure" lists two of them and "day or night?" the third
      When I choose "check exposure", keep one of its photos selected and press "done"
      Then the open step "check exposure" lists only the other photo
      And darktable shows only the other photo of the step

  @darktable-app
  Rule: Once a step has no photos left, the panel shows the whole folder again

    Scenario: Answering the last photo of a step
      Given a folder of three photos
      And the open step "check exposure" lists two of them and "day or night?" the third
      When I choose "day or night?" and press "day"
      Then darktable shows all three photos of the folder

  Rule: I answer "day or night?" with a button
    The button tags the photo "photoflow|day or night|day" or "…|night" and starts the tool on
    it. My answer wins over the scene brightness.

    Scenario Outline: My answer decides
      Given a photo with scene brightness 5
      And I answered "<answer>"
      When the photos are processed
      Then it is classified as <class>

      Examples:
        | answer    | class                    |
        | day       | a day photo              |
        | day+night | the question "day or night?" |

    @darktable-app
    Scenario: Answering in the panel
      Given a folder of three photos
      And the open step "check exposure" lists two of them and "day or night?" the third
      When I choose "day or night?" and press "day"
      Then the third photo carries the tag "photoflow|day or night|day"
      And the tool has been started on the third photo

  @darktable-app
  Rule: I choose a night's sky colour with a button
    The buttons "this night: neutral / violet" tag the photos darktable shows of the selected
    photo's night with the night colour (US-10) and start the tool on them, comparison duplicates
    included; photos outside the filter stay as they are. While a night is undecided, all its
    aurora photos carry the question, so the filter shows them all.

    Scenario: Choosing violet
      Given a folder of three photos
      And the open step "sky colour: neutral or violet?" lists all three
      When I choose "sky colour: neutral or violet?", keep one of its photos selected and press "violet"
      Then all three photos carry the tag "photoflow|night colour|violet"
      And the tool has been started on all three photos

    Scenario: Photos outside the filter stay as they are
      Given a folder of three photos
      And the open step "sky colour: neutral or violet?" lists two of them and "day or night?" the third
      When I choose "sky colour: neutral or violet?", keep one of its photos selected and press "violet"
      Then the first two photos carry the tag "photoflow|night colour|violet"
      And the third photo doesn't carry the tag "photoflow|night colour|violet"
      And the tool has been started on the first two photos

    Scenario: The comparison duplicates are shown with the night's photos
      Given a folder of three photos
      And the open step "sky colour: neutral or violet?" lists two of them and the third is a comparison duplicate
      When I choose "sky colour: neutral or violet?" in the to-do panel
      Then darktable shows all three photos of the folder

  @darktable-app
  Rule: For the selected photos, buttons switch the day look, dehaze and the sky colour
    The buttons start the tool on the selected photos with the choice. Once the tool's edit has
    it, the photo carries the same tag I can set by hand (US-9, US-10), in place of the opposite
    one; a photo the tool leaves alone keeps its tags.

    Scenario Outline: Pressing "<button>"
      Given a folder of three photos
      And the first photo carries the tag "<before>"
      When I select the first photo and press "<button>"
      Then the first photo carries the tag "<after>" and not "<before>"
      And the tool has been started on the first photo

      Examples:
        | button     | before                  | after                   |
        | sigmoid    | photoflow\|look\|agx      | photoflow\|look\|sigmoid  |
        | AgX        | photoflow\|look\|sigmoid  | photoflow\|look\|agx      |
        | dehaze on  | photoflow\|dehaze\|off    | photoflow\|dehaze\|on     |
        | dehaze off | photoflow\|dehaze\|on     | photoflow\|dehaze\|off    |

    Scenario: A look button on a photo I edited by hand
      Given a photo I edited by hand
      When I select it and press "sigmoid"
      Then it carries the tag "photoflow|left alone|edited by hand"
      And it doesn't carry the tag "photoflow|look|sigmoid"

    Scenario: One aurora photo in the other sky colour
      Given an aurora photo the tool has edited in a "neutral" night
      When I select it and press "violet sky"
      Then its sky background is "blue-violet"
      And it carries the tag "photoflow|sky colour|violet"

  @darktable-app
  Rule: The panel shows the state of the selected photos
    A line "selected: …" sums up their edits, from their tags; a button is inactive when it would
    change nothing for them: the day look and dehaze only for day photos, the sky colour only for
    aurora photos, nothing for photos edited by hand.

    Scenario Outline: <photo>
      Given a folder of three photos
      And the first photo carries the tags "<tags>"
      When I select the first photo
      Then the panel shows "<line>"
      And only the buttons "<active>" can be pressed

      Examples:
        | photo                    | tags                                                 | line                                 | active                                          |
        | A day photo in sigmoid   | photoflow\|class\|day+photoflow\|look\|sigmoid       | selected: day · sigmoid · dehaze off | AgX, dehaze on, process again, Export for print |
        | A violet aurora photo    | photoflow\|class\|aurora+photoflow\|sky\|blue-violet | selected: aurora · violet sky        | neutral sky, process again, Export for print    |
        | A photo I edited by hand | photoflow\|left alone\|edited by hand                | selected: edited by hand             | process again, Export for print                 |

    Scenario: Two photos in different looks
      Given a folder of three photos
      And the first photo carries the tags "photoflow|class|day+photoflow|look|sigmoid"
      And the second photo carries the tag "photoflow|class|day"
      When I select the first two photos
      Then the panel shows "selected: 2 photos · day · sigmoid 1, AgX 1 · dehaze off"
      And only the buttons "AgX, sigmoid, dehaze on, mark and stitch, process again, Export for print" can be pressed

  @darktable-app
  Rule: "process again" starts the selected photos from scratch
    It forgets my choices on them (look, dehaze, sky colour, night colour, day or night), not
    those on other photos: a night colour on another photo of the night still holds for them.

    Scenario: Choices are forgotten for the selected photo only
      Given a folder of three photos
      And the first photo carries the tags "photoflow|look|sigmoid+photoflow|dehaze|on+photoflow|sky colour|violet+photoflow|night colour|violet+photoflow|day or night|day"
      And the second photo carries the tag "photoflow|night colour|violet"
      When I select the first photo and press "process again"
      Then the first photo carries none of the tags "photoflow|look|sigmoid+photoflow|dehaze|on+photoflow|sky colour|violet+photoflow|night colour|violet+photoflow|day or night|day"
      And the second photo still carries the tag "photoflow|night colour|violet"

    Scenario: The night keeps its colour
      Given a folder of three photos
      And the second photo carries the tag "photoflow|night colour|violet"
      When I select the first photo and press "process again"
      Then the night colour of the second photo has been handed over with it
