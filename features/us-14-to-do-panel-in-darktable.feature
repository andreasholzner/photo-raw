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
    The button tags the selected photo with the night colour (US-10) and starts the tool on the
    folder's aurora photos, their comparison duplicates included.

    Scenario: Choosing violet
      Given a folder of three photos
      And the open step "sky colour: neutral or violet?" lists all three
      When I choose "sky colour: neutral or violet?", keep one of its photos selected and press "violet"
      Then that photo carries the tag "photoflow|night colour|violet"
      And the tool has been started on all three photos

    Scenario: The comparison duplicates are shown with the night's photos
      Given a folder of three photos
      And the open step "sky colour: neutral or violet?" lists two of them and the third is a comparison duplicate
      When I choose "sky colour: neutral or violet?" in the to-do panel
      Then darktable shows all three photos of the folder

  @darktable-app
  Rule: For the selected photos, buttons switch the day look and dehaze and start the tool again
    The buttons set the same tags I can set by hand (US-9) and replace the opposite one.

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
